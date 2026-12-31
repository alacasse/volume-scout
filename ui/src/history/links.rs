//! Format the backend's ordered occurrences once for both display and search.
//! A channel label alone need not distinguish two paths or their states.
use crate::{
    i18n::Lang,
    wire::{LinkKind, LinkSide, Links, Occurrence, OccurrenceKind as Role},
};
use std::collections::{HashMap, HashSet};

pub(super) struct LinkView {
    pub title: String,
    pub note: Option<String>,
    pub markers: Vec<(&'static str, String)>,
    pub groups: Vec<Group>,
}
pub(super) struct Group {
    pub name: String,
    pub number: Option<String>,
    pub paths: Vec<Path>,
}
pub(super) struct Path {
    pub role: &'static str,
    pub channel: String,
    pub before: Option<String>,
    pub after: String,
    pub ports: String,
}

impl LinkView {
    pub fn new(tr: Lang, links: &Links, time: &str, terms: &mut Vec<String>) -> Self {
        let (title, note) = heading(tr, links);
        terms.push(title.clone());
        terms.extend(note.iter().cloned());
        // Keep the old count searchable. The inspector already states that
        // no links were visible when coverage returned.
        let note = note.filter(|_| links.kind != LinkKind::Resumed || links.after_count != Some(0));
        let event = links.event;
        terms.push(tr.fmt(
            "Reception {number} · {date} · {time}",
            &[("number", &event), ("date", &links.date), ("time", &time)],
        ));
        terms.push(tr.fmt("No. {number}", &[("number", &event)]));
        terms.push(tr.tr("Event reading").into());
        terms.push(tr.tr("Event date").into());
        if links.kind == LinkKind::Change
            && let (Some(a), Some(b)) = (links.before_count, links.after_count)
        {
            terms.push(if a == b {
                tr.fmt(
                    "Links · {count} → {count} · Ports changed",
                    &[("count", &b)],
                )
            } else {
                tr.fmt(
                    "Links · {before} → {after}",
                    &[("before", &a), ("after", &b)],
                )
            });
            terms.push(tr.tr("Visible links").into());
            terms.push(tr.tr("Total").into());
        }
        if links.after_count == Some(0) {
            terms.push(tr.tr("No visible links").into());
        }
        let mut markers = Vec::new();
        if let Some(start) = links.interrupted_at
            && start != event
        {
            markers.push((
                "interruption",
                tr.fmt("Observation interrupted at {number}", &[("number", &start)]),
            ));
        }
        if let Some(end) = links.resumed_at
            && end != event
        {
            markers.push((
                "resumption",
                tr.fmt("Resumed at {number}", &[("number", &end)]),
            ));
        }
        terms.extend(markers.iter().map(|(_, text)| text.clone()));
        if !links.destinations.is_empty() {
            terms.push(tr.tr("Playback ports → destination ports").into());
        }
        let groups = links
            .destinations
            .iter()
            .enumerate()
            .map(|(index, dest)| {
                let mut name = match (&dest.before, &dest.after) {
                    (Some(a), Some(b)) if a != b => {
                        tr.fmt("{before} → {after}", &[("before", a), ("after", b)])
                    }
                    (_, Some(s)) | (Some(s), _) => s.clone(),
                    _ => "—".into(),
                };
                let number = (links.destinations.len() > 1).then(|| {
                    let n = index + 1;
                    name = tr.fmt("{number}. {name}", &[("number", &n), ("name", &name)]);
                    tr.fmt("Destination {number}", &[("number", &n)])
                });
                terms.push(name.clone());
                terms.extend(number.iter().cloned());
                let paths = describe(tr, &dest.occurrences);
                for path in &paths {
                    terms.push(path.channel.clone());
                    terms.extend(path.before.iter().cloned());
                    terms.push(path.after.clone());
                    terms.push(path.ports.clone());
                }
                Group {
                    name,
                    number,
                    paths,
                }
            })
            .collect();
        Self {
            title,
            note,
            markers,
            groups,
        }
    }
}

fn heading(tr: Lang, links: &Links) -> (String, Option<String>) {
    match links.kind {
        LinkKind::Interrupted => {
            return (
                tr.tr("Link tracking interrupted").into(),
                Some(tr.tr("The complete set of links is unknown.").into()),
            );
        }
        LinkKind::Resumed => {
            return (
                tr.tr("Link tracking resumed").into(),
                links
                    .after_count
                    .map(|n| tr.fmt("Observed at resumption · {count}", &[("count", &n)])),
            );
        }
        LinkKind::Change => (),
    }
    let title = match (links.before_count, links.after_count) {
        (Some(1), Some(0)) => tr.tr("Last visible link removed").into(),
        (Some(1), Some(1)) if links.destinations.len() == 1 => tr.tr("Link changed port").into(),
        (Some(1), Some(1)) => tr.tr("Link changed destination").into(),
        _ => {
            let paths = links.destinations.iter().flat_map(|d| &d.occurrences);
            let added = paths.clone().filter(|p| p.kind == Role::Added).count();
            let removed = paths.filter(|p| p.kind == Role::Removed).count();
            let mut parts = vec![];
            if added > 0 {
                parts.push(tr.plural("{n} link added", "{n} links added", added));
            }
            if removed > 0 {
                parts.push(tr.plural("{n} link removed", "{n} links removed", removed));
            }
            parts.join(" · ")
        }
    };
    (
        title,
        links
            .interrupted_at
            .map(|_| tr.tr("After resumption").into()),
    )
}

fn channel(tr: Lang, side: &LinkSide) -> String {
    let a = &side.output;
    let b = &side.input;
    if let Some(code) = a.channel.as_deref()
        && !code.is_empty()
        && a.channel == b.channel
    {
        return match code {
            "FL" => tr.tr("Left (FL)"),
            "FR" => tr.tr("Right (FR)"),
            _ => code,
        }
        .into();
    }
    let from = a
        .channel
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&a.label);
    let to = b
        .channel
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&b.label);
    tr.fmt("{before} → {after}", &[("before", &from), ("after", &to)])
}

fn endpoints(side: &LinkSide) -> String {
    format!("{} → {}", side.output.label, side.input.label)
}

fn describe(tr: Lang, items: &[Occurrence]) -> Vec<Path> {
    let mut counts = HashMap::new();
    let mut roles = HashMap::new();
    let paths = items
        .iter()
        .map(|item| {
            let pairs = item
                .before
                .iter()
                .chain(&item.after)
                .map(|s| (&s.output.channel, &s.input.channel))
                .collect::<HashSet<_>>();
            for pair in &pairs {
                *counts.entry(*pair).or_insert(0) += 1;
                *roles.entry((item.kind, *pair)).or_insert(0) += 1;
            }
            (item, pairs)
        })
        .collect::<Vec<_>>();
    paths
        .into_iter()
        .filter_map(|(item, pairs)| {
            let old = item.before.as_ref();
            let new = item.after.as_ref();
            let side = new.or(old)?;
            let mut ports = endpoints(side);
            let mut channel_name = channel(tr, side);
            if let (Some(a), Some(b)) = (old, new)
                && pairs.len() > 1
            {
                ports = tr.fmt(
                    "Before · {before} / After · {after}",
                    &[("before", &endpoints(a)), ("after", &endpoints(b))],
                );
                channel_name = tr.fmt(
                    "Before · {before} / After · {after}",
                    &[("before", &channel(tr, a)), ("after", &channel(tr, b))],
                );
            }
            if pairs.iter().any(|pair| counts[pair] > 1) {
                channel_name = ports.clone();
            }
            let mut before = old.map(|s| tr.fmt("Present · {state}", &[("state", &s.state_text)]));
            let state = &side.state_text;
            let (role, after, mut ports) = match item.kind {
                Role::Added => {
                    before = Some(tr.tr("Absent").into());
                    (
                        "added",
                        tr.fmt("Added · {state}", &[("state", state)]),
                        tr.fmt("Added · {ports}", &[("ports", &ports)]),
                    )
                }
                Role::Removed => (
                    "removed",
                    tr.tr("Removed").into(),
                    tr.fmt("Removed · {ports}", &[("ports", &ports)]),
                ),
                Role::Kept => {
                    if pairs.len() == 1 && old.is_some_and(|a| a.state == side.state) {
                        before = None;
                    }
                    (
                        "kept",
                        tr.fmt("Kept · {state}", &[("state", state)]),
                        tr.fmt("Kept · {ports}", &[("ports", &ports)]),
                    )
                }
                Role::Observed => (
                    "observed",
                    tr.fmt("Observed · {state}", &[("state", state)]),
                    tr.fmt("Observed · {ports}", &[("ports", &ports)]),
                ),
            };
            if pairs.iter().any(|pair| roles[&(item.kind, *pair)] > 1) {
                let text = if let Some(a) = old
                    && a.state != side.state
                {
                    tr.fmt(
                        "{before} → {after}",
                        &[("before", &a.state_text), ("after", state)],
                    )
                } else {
                    state.clone()
                };
                ports = tr.fmt("{ports} · {state}", &[("ports", &ports), ("state", &text)]);
            }
            Some(Path {
                role,
                channel: channel_name,
                before,
                after,
                ports,
            })
        })
        .collect()
}
