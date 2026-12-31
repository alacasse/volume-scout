use super::Lang;
use crate::{
    cards::opening_state,
    model::{App, Snapshot},
    profiles::{typed_key, visible},
};
use volume_scout_core::{Playback, ProfileStatus, SavedProfile};
use volume_scout_observer::{Connections, Coverage, Destination, LinkState, NodeKind};

impl Lang {
    pub(crate) fn link_state(self, state: LinkState) -> &'static str {
        match state {
            LinkState::Unknown => self.tr("State unknown"),
            LinkState::Error => self.tr("Error"),
            LinkState::Unlinked => self.tr("Unlinked"),
            LinkState::Init => self.tr("Initializing"),
            LinkState::Negotiating => self.tr("Negotiating"),
            LinkState::Allocating => self.tr("Allocating"),
            LinkState::Paused => self.tr("Paused"),
            LinkState::Active => self.tr("Active"),
        }
    }

    pub(crate) fn destination(self, destination: &Destination) -> String {
        let kind = match destination.node.kind {
            NodeKind::Sink => self.tr("Logical output"),
            NodeKind::Intermediate => self.tr("Intermediate"),
            NodeKind::Playback => self.tr("Playback node"),
            NodeKind::Unknown => self.tr("Unknown type"),
        };
        let name = destination
            .node
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(self.tr("Unnamed"));
        format!("{kind} · {}", name.replace(char::is_control, " "))
    }

    /// Direct links only. Coverage describes the graph, never audibility.
    pub fn connections(self, value: Option<&Connections>) -> String {
        let Some(value) = value else {
            return self.tr("Links unknown").into();
        };
        let mut parts = Vec::new();
        match value.coverage {
            Coverage::Lost => return self.tr("Links unknown").into(),
            Coverage::Discovering => parts.push(self.tr("Finding links…").into()),
            Coverage::Partial => parts.push(self.tr("Partial view").into()),
            Coverage::Ready if value.destinations.is_empty() => {
                return self.tr("No visible links").into();
            }
            Coverage::Ready => {}
        }
        // Keep the state visible even when the first name is ellipsized.
        let mut states = value
            .destinations
            .iter()
            .flat_map(|dest| dest.links.iter().map(|link| link.state));
        if let Some(state) = states.next() {
            if states.any(|other| other != state) {
                parts.push(self.tr("Mixed states").into());
            } else if state != LinkState::Active {
                parts.push(self.link_state(state).into());
            }
        }
        if value.destinations.len() > 1 {
            let count = value.destinations.len();
            parts.push(self.format(
                self.plural("{count} destination", "{count} destinations", count),
                &[("count", count.to_string())],
            ));
        }
        parts.extend(value.destinations.iter().map(|dest| self.destination(dest)));
        parts.join(" · ")
    }

    pub fn connection_details(self, number: u64, value: Option<&Connections>) -> String {
        let mut lines = vec![self.format(
            self.tr("Playback #{number} · Direct links"),
            &[("number", number.to_string())],
        )];
        let Some(value) =
            value.filter(|v| v.coverage != Coverage::Lost && !v.destinations.is_empty())
        else {
            lines.push(self.connections(value));
            return lines.join("\n");
        };
        if value.coverage != Coverage::Ready {
            lines.push(self.tr("Incomplete view").into());
        }
        let channel = |label: &Option<String>| {
            label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("?")
                .replace(char::is_control, " ")
        };
        for (i, dest) in value.destinations.iter().enumerate() {
            // List each incarnation, even when two labels are identical.
            let title = self.destination(dest);
            lines.push(if value.destinations.len() > 1 {
                format!("{}. {title}", i + 1)
            } else {
                title
            });
            for link in &dest.links {
                lines.push(format!(
                    "  {} → {}   ·   {}",
                    channel(&link.output.channel),
                    channel(&link.input.channel),
                    self.link_state(link.state)
                ));
            }
        }
        lines.join("\n")
    }

    fn mute(self, mute: Option<bool>) -> &'static str {
        match mute {
            Some(true) => self.ctx("playback", "Muted"),
            Some(false) => self.ctx("playback", "Unmuted"),
            None => self.tr("Mute unknown"),
        }
    }

    pub(crate) fn channels(self, channels: Option<&[f64]>) -> String {
        let Some(channels) = channels else {
            return self.tr("Channels unknown").into();
        };
        let values = channels
            .iter()
            .map(|&n| self.exact_level(n))
            .collect::<Vec<_>>()
            .join(" · ");
        self.format(self.tr("Channels  {levels}"), &[("levels", values)])
    }

    pub(crate) fn exact_level(self, value: f64) -> String {
        self.decimal(&value.to_string())
    }

    pub(crate) fn exact_factor(self, value: Option<f64>) -> String {
        match value {
            Some(v) => format!("{}×", self.exact_level(v)),
            None => self.level(None),
        }
    }

    fn reading(self, p: &Playback) -> String {
        self.format(
            self.tr("#{number}   Gain {gain}   ·   {mute}"),
            &[
                ("number", p.id.0.to_string()),
                (
                    "gain",
                    p.gain
                        .map_or_else(|| self.level(None), |v| self.exact_level(v)),
                ),
                ("mute", self.mute(p.mute).into()),
            ],
        )
    }

    pub fn playbacks(self, open: &[Playback], app: Option<&App>) -> String {
        open.iter()
            .map(|p| {
                let index = app.filter(|a| a.members.len() > 1).and_then(|a| {
                    a.members
                        .iter()
                        .position(|m| Some(m.identity.id) == p.identity)
                });
                let mut line = self.format(
                    self.tr("Playback {reading}   ·   Mixing ceiling {ceiling}"),
                    &[
                        ("reading", self.reading(p)),
                        ("ceiling", self.exact_factor(p.ceiling)),
                    ],
                );
                if let Some(index) = index {
                    line.push_str("   ·   ");
                    line.push_str(&self.format(
                        self.tr("Identity #{number}"),
                        &[("number", (index + 1).to_string())],
                    ));
                }
                line.push('\n');
                line.push_str(&self.channels(p.channels.as_deref()));
                line
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub(crate) fn freshness(self, status: ProfileStatus) -> &'static str {
        match status {
            ProfileStatus::Unknown => self.tr("No complete scan"),
            ProfileStatus::Stale => self.tr("Outdated scan"),
            ProfileStatus::Current => self.ctx("profile", "Last complete scan"),
        }
    }

    pub(crate) fn saved_levels(self, p: &SavedProfile) -> String {
        self.format(
            self.tr("Saved gain {gain}   ·   {mute}"),
            &[
                (
                    "gain",
                    p.gain
                        .map_or_else(|| self.level(None), |value| self.exact_level(value)),
                ),
                ("mute", self.mute(p.mute).into()),
            ],
        )
    }

    pub fn app_summary(self, app: &App, snapshot: &Snapshot, history_failed: bool) -> String {
        let mut summary = match app.open.as_deref() {
            None => return self.tr("Activity unknown").into(),
            Some([]) => self.tr("Inactive").to_owned(),
            Some(open) => return self.count(open.len()),
        };
        for (profile, owner) in visible(snapshot, history_failed) {
            if let Some(id) = owner
                && let Some(index) = app.members.iter().position(|m| m.identity.id == *id)
            {
                summary.push_str("   ·   ");
                summary.push_str(&self.format(
                    self.tr("Saved gain {gain} (identity #{number})   ·   {freshness}"),
                    &[
                        ("gain", self.level(profile.gain)),
                        ("number", (index + 1).to_string()),
                        ("freshness", self.freshness(snapshot.freshness).into()),
                    ],
                ));
            }
        }
        summary
    }

    pub fn details(self, app: &App, snapshot: &Snapshot, history_failed: bool) -> String {
        let mut blocks = Vec::new();
        if let Some(open) = &app.open
            && !open.is_empty()
        {
            blocks.push(self.playbacks(open, Some(app)));
        }
        for (index, member) in app.members.iter().enumerate() {
            let id = member.identity.id;
            let mut lines = vec![self.format(
                self.tr("Identity #{number}   ·   {name}"),
                &[
                    ("number", (index + 1).to_string()),
                    ("name", member.identity.label.clone()),
                ],
            )];
            if let Some(criteria) = &member.criteria {
                let props = criteria.properties();
                let fields = [
                    ("app_id", props.app_id),
                    ("name", props.name),
                    ("binary", props.binary),
                ]
                .into_iter()
                .filter_map(|(key, value)| value.map(|v| format!("{key}={v:?}")))
                .collect::<Vec<_>>();
                lines.push(fields.join("   ·   "));
            }
            if let Some(p) = &member.last {
                let reading = self.format(
                    self.tr("Last live reading   ·   {reading}"),
                    &[("reading", self.reading(p))],
                );
                lines.push(format!(
                    "{reading}   ·   {}",
                    opening_state(self, snapshot, p.id)
                ));
                lines.push(self.channels(p.channels.as_deref()));
            } else {
                lines.push(self.tr("No gain reading yet").into());
            }
            lines.push(match member.last_ceiling {
                Some((opening, value)) => format!(
                    "{}   ·   {}",
                    self.format(
                        self.tr("Last mixing ceiling   ·   Playback #{number}   ·   {ceiling}"),
                        &[
                            ("number", opening.0.to_string()),
                            ("ceiling", self.exact_factor(Some(value))),
                        ],
                    ),
                    opening_state(self, snapshot, opening)
                ),
                None => self.tr("No ceiling reading yet").into(),
            });
            let mut linked = visible(snapshot, history_failed)
                .iter()
                .filter(|(_, owner)| *owner == Some(id))
                .peekable();
            if history_failed {
                lines.push(self.tr("Settings hidden. Restart after fixing the history file so hidden keys can be checked.").into());
            } else {
                lines.push(self.freshness(snapshot.freshness).into());
                if snapshot.freshness != ProfileStatus::Unknown && linked.peek().is_none() {
                    lines.push(self.tr("No linked saved profile").into());
                }
            }
            for (profile, _) in linked {
                lines.push(typed_key(&profile.key));
                lines.push(self.saved_levels(profile));
                lines.push(self.channels(profile.channels.as_deref()));
            }
            blocks.push(lines.join("\n"));
        }
        blocks.join("\n\n")
    }
}
