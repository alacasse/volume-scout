//! Distinguish retained changes, missing measurements and new references.
use super::{Fields, Lang, channels, exact, mute};
use volume_scout_observer::{Comparison, FieldChange, Levels};
use volume_scout_panel_contract::{self as wire, Field, Pair, Setting};

#[cfg_attr(test, derive(Clone))]
pub(super) struct Evidence {
    pub(super) main: Vec<String>,
    notes: Vec<Note>,
    mute_text: Option<&'static str>,
    pub(super) title: String,
    missing_fields: Vec<Measurement>,
    identical_fields: Vec<Measurement>,
    baseline_fields: Vec<Measurement>,
    pub(super) missing: Vec<(&'static str, &'static str)>,
    pub(super) receipt: super::Receipt,
    pub(super) identical: Vec<(&'static str, String)>,
    pairs: Vec<Pair>,
    pub(super) channels: Option<channels::Channels>,
    pub(super) positions: Option<(String, String)>,
    pub(super) baseline: Vec<(&'static str, String)>,
    pub(super) tracking: Vec<Tracking>,
    explanation: String,
}

// Channel evidence can describe a tracking event even when one side
// of the comparison is absent. Keep every index available to the client.
#[cfg_attr(test, derive(Clone))]
enum Note {
    Fact(String),
    Channels {
        channels: Vec<(String, String, String)>,
        terms: String,
    },
}

impl Note {
    fn channels(ch: &channels::Channels) -> Self {
        Self::Channels {
            channels: ch.rows.clone(),
            terms: ch.summary.clone(),
        }
    }

    fn terms(&self) -> &str {
        match self {
            Self::Fact(text) => text,
            Self::Channels { terms, .. } => terms,
        }
    }
}

fn state(lang: Lang, muted: Option<bool>) -> &'static str {
    match muted {
        Some(true) => lang.ctx("mute", "On"),
        Some(false) => lang.ctx("mute", "Off"),
        None => lang.ctx("mute", "Unknown"),
    }
}

struct Context {
    caption: Option<String>,
    detail: String,
    previous_caption: String,
}

fn unchanged(lang: Lang, c: &Comparison) -> Context {
    let levels = &c.after.levels;
    let mut caption = Vec::new();
    let mut detail = Vec::new();
    let mut previous = Vec::new();
    if c.mute == FieldChange::Unchanged && levels.mute == Some(true) {
        caption.push(lang.tr("Mute unchanged · On").to_owned());
        detail.push(lang.tr("muted").to_owned());
        previous.push(lang.tr("Still muted").to_owned());
    }
    for (change, value, label, reading, alias) in [
        (
            c.ceiling,
            levels.ceiling,
            lang.tr("Ceiling unchanged at {value}"),
            lang.tr("ceiling {value}"),
            lang.tr("Ceiling still {value}"),
        ),
        (
            c.gain,
            levels.gain,
            lang.tr("Gain unchanged at {value}"),
            lang.tr("gain {value}"),
            lang.tr("Gain still {value}"),
        ),
    ] {
        if change == FieldChange::Unchanged
            && let Some(n) = value
        {
            let args = [("value", exact(lang, n))];
            caption.push(lang.format(label, &args));
            detail.push(lang.format(reading, &args));
            previous.push(lang.format(alias, &args));
        }
    }
    if c.mute == FieldChange::Unchanged && levels.mute == Some(false) {
        let unmuted = mute(lang, levels.mute);
        caption.push(unmuted.into());
        detail.push(unmuted.into());
        previous.push(unmuted.into());
    }
    let detail = if detail.is_empty() {
        String::new()
    } else {
        lang.format(
            lang.tr("At this reception: {readings}"),
            &[("readings", detail.join(" · "))],
        )
    };
    Context {
        caption: (!caption.is_empty()).then(|| caption.join(" · ")),
        detail,
        previous_caption: previous.join(" · "),
    }
}

#[cfg_attr(test, derive(Clone))]
pub(super) struct Tracking {
    resumed: bool,
    title: &'static str,
    note: &'static str,
    fields: Vec<Measurement>,
    pub(super) values: Vec<(&'static str, String)>,
    affected: Vec<&'static str>,
}

#[cfg_attr(test, derive(Clone))]
struct Measurement {
    id: Field,
    name: &'static str,
    value: String,
    mute: Option<bool>,
    unknown: &'static str,
}

trait FieldText {
    fn name(self, lang: Lang) -> &'static str;
    fn unknown(self, lang: Lang) -> &'static str;
    fn reading(self, lang: Lang, value: String) -> Measurement;
}
impl FieldText for Field {
    fn name(self, lang: Lang) -> &'static str {
        match self {
            Self::Gain => lang.tr("Gain"),
            Self::Ceiling => lang.tr("Ceiling"),
            Self::Mute => lang.tr("Mute"),
            Self::Left => lang.tr("Left"),
            Self::Right => lang.tr("Right"),
            Self::Channels => lang.tr("Channels"),
            Self::Map => lang.tr("Positions"),
        }
    }

    fn unknown(self, lang: Lang) -> &'static str {
        match self {
            Self::Mute => lang.ctx("mute", "Unknown"),
            Self::Channels => lang.ctx("channels", "Unknown"),
            Self::Map => lang.ctx("positions", "Unknown"),
            Self::Gain | Self::Ceiling | Self::Left | Self::Right => lang.ctx("level", "Unknown"),
        }
    }

    fn reading(self, lang: Lang, value: String) -> Measurement {
        Measurement {
            id: self,
            name: self.name(lang),
            value,
            mute: None,
            unknown: self.unknown(lang),
        }
    }
}

fn statuses(c: &Comparison) -> [(Field, FieldChange); 5] {
    [
        (Field::Gain, c.gain),
        (Field::Ceiling, c.ceiling),
        (Field::Mute, c.mute),
        (Field::Channels, c.channels),
        (Field::Map, c.map),
    ]
}

fn pairs_of(fields: &[Measurement]) -> Vec<(&'static str, String)> {
    fields.iter().map(|f| (f.name, f.value.clone())).collect()
}

fn measurements(
    lang: Lang,
    c: &Comparison,
    change: FieldChange,
    levels: &Levels,
) -> Vec<Measurement> {
    let mut values = Vec::new();
    for (id, field, value) in [
        (Field::Gain, c.gain, levels.gain),
        (Field::Ceiling, c.ceiling, levels.ceiling),
    ] {
        if field == change
            && let Some(value) = value
        {
            values.push(id.reading(lang, exact(lang, value)));
        }
    }
    if c.mute == change {
        values.push(Measurement {
            mute: levels.mute,
            ..Field::Mute.reading(lang, state(lang, levels.mute).into())
        });
    }
    // Both sides can become identifiable when either the map or the
    // vector returns. Only one new reference is available per side.
    if matches!(change, FieldChange::Resumed | FieldChange::Baseline)
        && (c.channels == change || (c.map == change && c.channels == FieldChange::Unchanged))
        && let Some((pair, _)) =
            crate::model::stereo(levels.channels.as_deref(), levels.map.as_deref())
    {
        values.push(Field::Left.reading(lang, exact(lang, pair[0])));
        values.push(Field::Right.reading(lang, exact(lang, pair[1])));
    } else if c.channels == change
        && let Some(vector) = &levels.channels
    {
        let vector = vector
            .iter()
            .map(|v| exact(lang, *v))
            .collect::<Vec<_>>()
            .join(" · ");
        values.push(Field::Channels.reading(lang, vector));
    }
    if c.map == change
        && let Some(map) = &levels.map
    {
        let order = match crate::model::stereo_reversed(map) {
            Some(false) => lang.tr("Left · Right").into(),
            Some(true) => lang.tr("Right · Left").into(),
            None => map.join(" · ").replace(char::is_control, " "),
        };
        values.push(Field::Map.reading(lang, order));
    }
    values
}

fn channel_result(lang: Lang, ch: &channels::Channels, a: &Levels, b: &Levels) -> (String, bool) {
    let has_levels = !ch.rows.is_empty();
    if a.map != b.map && a.map.is_some() && b.map.is_some() {
        return (ch.title.clone(), has_levels);
    }
    if ch.by_side {
        let stereo = |levels: &Levels| {
            crate::model::stereo(levels.channels.as_deref(), levels.map.as_deref())
        };
        if let (Some((old, _)), Some((new, _))) = (stereo(a), stereo(b)) {
            let title = if old[0] > new[0] && old[1] > new[1] {
                lang.tr("Both levels fell")
            } else if old[0] < new[0] && old[1] < new[1] {
                lang.tr("Both levels rose")
            } else {
                lang.tr("Levels by side")
            };
            return (title.into(), has_levels);
        }
    }
    let mut changed = ch
        .rows
        .iter()
        .zip(&ch.levels)
        .filter(|(_, values)| values.is_none_or(|[from, to]| from != to));
    if let Some(((name, from, to), Some(_))) = changed.next()
        && changed.next().is_none()
        && b.map.is_none()
    {
        return (super::delta(lang, name, from, to), false);
    }
    (ch.title.clone(), has_levels)
}

impl Evidence {
    pub(super) fn description(&self) -> String {
        self.main
            .iter()
            .map(String::as_str)
            .chain(self.notes.iter().map(Note::terms))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub(super) fn new(
        lang: Lang,
        c: &Comparison,
        fields: Fields,
        search: &mut String,
        mut receipt: super::Receipt,
    ) -> Self {
        let before = c.before.as_ref().expect("retained comparison");
        let (a, b) = (&before.levels, &c.after.levels);
        let mut changes = Vec::new();
        let mut pairs = Vec::new();
        for (name, active, old, new, gain) in [
            (lang.tr("Gain"), fields.gain, a.gain, b.gain, true),
            (
                lang.tr("Ceiling"),
                fields.ceiling,
                a.ceiling,
                b.ceiling,
                false,
            ),
        ] {
            if active && let (Some(old), Some(new)) = (old, new) {
                let from = exact(lang, old);
                let to = exact(lang, new);
                changes.push(super::delta(lang, name, &from, &to));
                pairs.push(Pair {
                    name: name.into(),
                    from,
                    to,
                    setting: if gain {
                        Setting::Gain(old, new)
                    } else {
                        Setting::Ceiling(())
                    },
                });
            }
        }
        if fields.settings.mute
            && let (Some(old), Some(new)) = (a.mute, b.mute)
        {
            changes.push(
                if b.mute == Some(true) {
                    lang.tr("Mute turned on")
                } else {
                    lang.tr("Mute turned off")
                }
                .to_owned(),
            );
            pairs.push(Pair {
                name: lang.tr("Mute").into(),
                from: state(lang, a.mute).into(),
                to: state(lang, b.mute).into(),
                setting: Setting::Mute(old, new),
            });
        }
        // Retention determines which filters find an event. The complete
        // pair of readings still explains a retained vector permutation.
        let channel_event = fields.settings.channels || fields.settings.map;
        let order_changed = channel_event && c.map == FieldChange::Changed;
        let channels = (channel_event
            || (fields.settings.tracking
                && (c.map == FieldChange::Resumed || c.channels == FieldChange::Resumed)
                && b.channels.is_some()))
        .then(|| channels::compare(lang, a, b));
        if let Some(channel) = &channels
            && channel_event
        {
            let summary = if order_changed || channel.rows.is_empty() {
                [channel.title.as_str(), channel.summary.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            } else if a.map.is_none() && b.map.is_none() {
                format!("{} · {}", channel.summary, lang.tr("Positions unavailable"))
            } else {
                channel.summary.clone()
            };
            changes.push(summary);
        }
        let positions = if order_changed && let (Some(old), Some(new)) = (&a.map, &b.map) {
            // A map is evidence in its own right, even with no levels or
            // without a unique interpretation as a left/right pair.
            let order = |v: &[String]| v.join(" · ").replace(char::is_control, " ");
            Some((order(old), order(new)))
        } else {
            None
        };
        let mut tracking = Vec::new();
        // A different category can retain this pair after tracking has
        // expired. Keep the gap in the inspector without restoring the
        // expired filter, list caption or search terms.
        for (status, title, note, levels) in [
            (
                FieldChange::Interrupted,
                lang.tr("Tracking interrupted"),
                lang.tr("Last values before the gap"),
                a,
            ),
            (
                FieldChange::Resumed,
                lang.tr("Tracking resumed"),
                lang.tr("New references · any change during the gap cannot be dated"),
                b,
            ),
        ] {
            let readings = measurements(lang, c, status, levels);
            if !readings.is_empty() {
                let affected = statuses(c)
                    .into_iter()
                    .filter(|(_, change)| *change == status)
                    .map(|(id, _)| id.name(lang))
                    .collect::<Vec<_>>();
                if fields.settings.tracking {
                    changes.push(format!("{title} · {}", affected.join(", ")));
                }
                tracking.push(Tracking {
                    resumed: status == FieldChange::Resumed,
                    title,
                    note,
                    values: pairs_of(&readings),
                    fields: readings,
                    affected,
                });
            }
        }
        // Index the previous wording too, including every individual delta
        // when several settings share a shorter result on the first line.
        let context = unchanged(lang, c);
        search.push_str(&format!(
            " {} {} {}",
            changes.join(" · "),
            context.previous_caption,
            context.caption.as_deref().unwrap_or_default()
        ));
        let mut main = changes[..pairs.len()].to_vec();
        let mut notes = Vec::new();

        let mut title = String::new();
        let count =
            pairs.len() + usize::from(fields.settings.map) + usize::from(fields.settings.channels);
        if fields.gain
            && fields.ceiling
            && let Some(gain) = b.gain
            && b.ceiling == Some(gain)
        {
            let result = lang.format(
                lang.tr("Gain and ceiling at {value}"),
                &[("value", exact(lang, gain))],
            );
            main.splice(..2, [result.clone()]);
        }
        let original = [c.gain, c.ceiling, c.mute, c.channels, c.map]
            .into_iter()
            .filter(|change| *change == FieldChange::Changed)
            .count();
        if count > 1 && count != original {
            // Category quotas expire independently while the reference
            // readings may still explain more than the remaining filters.
            title = lang.tr("Several settings changed together").into();
        } else if count > 1 {
            title = lang.format(
                lang.plural(
                    "{count} setting changed",
                    "{count} settings changed together",
                    count,
                ),
                &[("count", count.to_string())],
            );
        } else if let [pair] = pairs.as_slice() {
            title = match pair.setting {
                Setting::Mute(..) => main[0].clone(),
                Setting::Gain(a, b) if a < b => lang.tr("Gain rose").into(),
                Setting::Gain(..) => lang.tr("Gain fell").into(),
                Setting::Ceiling(_) if a.ceiling < b.ceiling => lang.tr("Ceiling rose").into(),
                Setting::Ceiling(_) => lang.tr("Ceiling fell").into(),
            };
        }
        let mut explanation = String::new();
        if let Some(ch) = &channels {
            if channel_event {
                let (result, include_levels) = channel_result(lang, ch, a, b);
                if main.is_empty() {
                    title = if !include_levels {
                        ch.title.clone()
                    } else {
                        result.clone()
                    };
                    main.push(result);
                    explanation = ch.note.clone();
                } else if order_changed || !include_levels {
                    notes.push(Note::Fact(result));
                }
                if include_levels {
                    notes.push(Note::channels(ch));
                }
                if a.map.is_none() && b.map.is_none() {
                    notes.push(Note::Fact(lang.tr("Positions unavailable").into()));
                }
            } else if !ch.rows.is_empty() {
                search.push_str(&format!(" {}", ch.summary));
                if (c.map == FieldChange::Resumed && c.channels == FieldChange::Unchanged)
                    || (c.channels == FieldChange::Resumed && c.map == FieldChange::Unchanged)
                {
                    notes.push(Note::channels(ch));
                }
            }
        }
        for event in tracking.iter().filter(|_| fields.settings.tracking) {
            let label = if let [name] = event.affected.as_slice() {
                format!("{} · {name}", event.title)
            } else {
                let count = event.affected.len();
                let description = if event.resumed {
                    lang.plural(
                        "{count} reading available again",
                        "{count} readings available again",
                        count,
                    )
                } else {
                    lang.plural(
                        "{count} reading unavailable",
                        "{count} readings unavailable",
                        count,
                    )
                };
                lang.format(description, &[("count", count.to_string())])
            };
            if main.is_empty() {
                title = label.clone();
                main.push(label);
            } else {
                notes.push(Note::Fact(label));
            }
        }
        if count == 0 && tracking.len() == 2 {
            title = lang.tr("Some readings stopped, others resumed").into();
        }
        let muted = c.mute == FieldChange::Unchanged && b.mute == Some(true);
        let zero_ceiling = c.ceiling == FieldChange::Unchanged && b.ceiling == Some(0.);
        if notes.is_empty()
            && let Some(caption) = context.caption
            && (fields.settings.mute || muted || zero_ceiling)
        {
            if muted && zero_ceiling && c.gain == FieldChange::Changed {
                notes.push(Note::Fact(
                    lang.tr("Mute remains on · Ceiling at 0×").into(),
                ));
            } else {
                notes.push(Note::Fact(caption));
            }
        }
        // Keep aliases for the resulting state alongside the change itself.
        // The frontend chooses which facts to combine for a particular view.
        let mute_text = fields.settings.mute.then(|| mute(lang, b.mute));
        if let Some(text) = mute_text {
            search.push_str(&format!(" {} · {text}", main[0]));
        }
        if channel_event
            && let Some(ch) = &channels
            && ch.order.is_some()
        {
            let current = ch
                .rows
                .iter()
                .map(|(name, _, to)| super::reading(lang, name, to))
                .collect::<Vec<_>>()
                .join(" · ");
            search.push_str(&format!(" {} {current}", ch.title));
        }
        search.push_str(&format!(" {} {}", context.detail, title));
        let missing_fields = statuses(c)
            .into_iter()
            .filter(|(_, status)| *status == FieldChange::Unknown)
            .map(|(id, _)| id.reading(lang, id.unknown(lang).into()))
            .collect::<Vec<_>>();
        let missing = missing_fields.iter().map(|f| (f.name, f.unknown)).collect();
        let mut identical_fields = measurements(lang, c, FieldChange::Unchanged, b);
        let reversal = channels.as_ref().is_some_and(|ch| ch.order.is_some());
        // The reversal contains both vectors. Recovered side labels describe
        // only the event reading, so preserve the common ranks separately.
        let recovered_sides = c.channels == FieldChange::Unchanged
            && matches!(c.map, FieldChange::Resumed | FieldChange::Baseline)
            && crate::model::stereo(b.channels.as_deref(), b.map.as_deref()).is_some();
        if reversal || recovered_sides {
            identical_fields.retain(|field| field.id != Field::Channels);
        }
        let baseline_fields = measurements(lang, c, FieldChange::Baseline, b);
        // A map can change on the same reception that the vector vanishes
        // or returns. Only compare levels when both references have them.
        let channels =
            channels.filter(|_| channel_event && a.channels.is_some() && b.channels.is_some());
        receipt.complete(lang, c, fields, reversal, recovered_sides);
        Self {
            title,
            main,
            notes,
            mute_text,
            receipt,
            missing,
            explanation,
            identical: pairs_of(&identical_fields),
            baseline: pairs_of(&baseline_fields),
            missing_fields,
            identical_fields,
            baseline_fields,
            pairs,
            channels,
            positions,
            tracking,
        }
    }
}

impl From<Measurement> for wire::FieldValue {
    fn from(m: Measurement) -> Self {
        Self {
            id: m.id,
            name: m.name.into(),
            value: m.value,
            mute: m.mute,
            unknown: m.unknown.into(),
        }
    }
}

fn labels(values: Vec<(&str, String)>) -> Vec<(String, String)> {
    values
        .into_iter()
        .map(|(name, value)| (name.into(), value))
        .collect()
}

impl From<Tracking> for wire::Tracking {
    fn from(t: Tracking) -> Self {
        Self {
            resumed: t.resumed,
            title: t.title.into(),
            note: t.note.into(),
            fields: t.fields.into_iter().map(Into::into).collect(),
            values: labels(t.values),
            affected: t.affected.into_iter().map(str::to_owned).collect(),
        }
    }
}

impl From<Evidence> for wire::Evidence {
    fn from(e: Evidence) -> Self {
        Self {
            main: e.main,
            title: e.title,
            mute_text: e.mute_text.map(str::to_owned),
            notes: e
                .notes
                .into_iter()
                .map(|n| match n {
                    Note::Fact(text) => wire::Note::Fact(text),
                    Note::Channels { channels, .. } => wire::Note::Channels { channels },
                })
                .collect(),
            missing_fields: e.missing_fields.into_iter().map(Into::into).collect(),
            identical_fields: e.identical_fields.into_iter().map(Into::into).collect(),
            baseline_fields: e.baseline_fields.into_iter().map(Into::into).collect(),
            missing: e
                .missing
                .into_iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
            receipt: e.receipt.into(),
            identical: labels(e.identical),
            pairs: e.pairs,
            channels: e.channels.map(Into::into),
            positions: e.positions,
            baseline: labels(e.baseline),
            tracking: e.tracking.into_iter().map(Into::into).collect(),
            explanation: e.explanation,
        }
    }
}
