//! Render only comparisons made by the observer. Missing readings and new
//! references are separate from changes, even on a mixed reception.
use super::{Fields, Key, Lang, Record, channels, exact, mute};
use gtk4::{Box, Expander, Label, Orientation, pango, prelude::*};
use std::cell::Cell;
use volume_scout_observer::{Comparison, FieldChange, Levels};

#[derive(Clone, Copy)]
enum Setting {
    Gain(f64, f64),
    Ceiling,
    Mute(bool, bool),
}

struct Pair {
    name: &'static str,
    from: String,
    to: String,
    setting: Setting,
}

pub(super) struct Presentation {
    pub summary: String,
    pub(super) compact: Option<String>,
    pub(super) title: String,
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

fn state(lang: Lang, muted: Option<bool>) -> &'static str {
    match muted {
        Some(true) => lang.tr("On", "Activée"),
        Some(false) => lang.tr("Off", "Désactivée"),
        None => lang.tr("Unknown", "Inconnue"),
    }
}

struct Context {
    caption: String,
    detail: String,
    previous_caption: String,
}

fn unchanged(lang: Lang, c: &Comparison) -> Context {
    let levels = &c.after.levels;
    let mut caption = Vec::new();
    let mut detail = Vec::new();
    let mut previous = Vec::new();
    if c.mute == FieldChange::Unchanged && levels.mute == Some(true) {
        caption.push(
            lang.tr("Mute unchanged · On", "Sourdine maintenue")
                .to_owned(),
        );
        detail.push(lang.tr("muted", "en sourdine").to_owned());
        previous.push(lang.tr("Still muted", "Toujours en sourdine").to_owned());
    }
    for (name, change, value) in [
        (lang.tr("Ceiling", "Plafond"), c.ceiling, levels.ceiling),
        ("Gain", c.gain, levels.gain),
    ] {
        if change == FieldChange::Unchanged
            && let Some(n) = value
        {
            let number = exact(lang, n);
            caption.push(format!(
                "{name} {} {number}",
                lang.tr("unchanged at", "inchangé à")
            ));
            detail.push(format!(
                "{}{} {number}",
                name.to_lowercase(),
                lang.tr("", " de")
            ));
            previous.push(format!(
                "{name} {} {number}",
                lang.tr("still", "toujours à")
            ));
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
        format!(
            "{} {}",
            lang.tr("At this reception:", "À cette réception :"),
            detail.join(" · ")
        )
    };
    Context {
        caption: caption.join(" · "),
        detail,
        previous_caption: previous.join(" · "),
    }
}

pub(super) struct Tracking {
    resumed: bool,
    title: &'static str,
    note: &'static str,
    pub(super) values: Vec<(&'static str, String)>,
    affected: Vec<&'static str>,
}

fn by_side(lang: Lang, levels: &Levels) -> Option<[(&'static str, String); 2]> {
    let (pair, _) = crate::model::stereo(levels.channels.as_deref(), levels.map.as_deref())?;
    Some([
        (lang.tr("Left", "Gauche"), exact(lang, pair[0])),
        (lang.tr("Right", "Droite"), exact(lang, pair[1])),
    ])
}

fn measurements(
    lang: Lang,
    c: &Comparison,
    change: FieldChange,
    levels: &Levels,
) -> Vec<(&'static str, String)> {
    let mut values = Vec::new();
    for (name, field, value) in [
        ("Gain", c.gain, levels.gain),
        (lang.tr("Ceiling", "Plafond"), c.ceiling, levels.ceiling),
    ] {
        if field == change
            && let Some(value) = value
        {
            values.push((name, exact(lang, value)));
        }
    }
    if c.mute == change {
        values.push((lang.tr("Mute", "Sourdine"), state(lang, levels.mute).into()));
    }
    // Both sides can become identifiable when either the map or the
    // vector returns. Only one new reference is available per side.
    if matches!(change, FieldChange::Resumed | FieldChange::Baseline)
        && (c.channels == change || (c.map == change && c.channels == FieldChange::Unchanged))
        && let Some(pair) = by_side(lang, levels)
    {
        values.extend(pair);
    } else if c.channels == change
        && let Some(vector) = &levels.channels
    {
        let vector = vector
            .iter()
            .map(|v| exact(lang, *v))
            .collect::<Vec<_>>()
            .join(" · ");
        values.push((lang.tr("Channels", "Canaux"), vector));
    }
    if c.map == change
        && let Some(map) = &levels.map
    {
        let order = match crate::model::stereo_reversed(map) {
            Some(false) => lang.tr("Left · Right", "Gauche · Droite").into(),
            Some(true) => lang.tr("Right · Left", "Droite · Gauche").into(),
            None => map.join(" · ").replace(char::is_control, " "),
        };
        values.push(("Positions", order));
    }
    values
}

fn channel_result(lang: Lang, ch: &channels::Channels, a: &Levels, b: &Levels) -> (String, String) {
    let summary = ch.summary.clone();
    if a.map != b.map && a.map.is_some() && b.map.is_some() {
        return (ch.title.clone(), summary);
    }
    if ch.by_side {
        let stereo = |levels: &Levels| {
            crate::model::stereo(levels.channels.as_deref(), levels.map.as_deref())
        };
        if let (Some((old, _)), Some((new, _))) = (stereo(a), stereo(b)) {
            let title = if old[0] > new[0] && old[1] > new[1] {
                lang.tr("Both levels fell", "Les deux niveaux baissent")
            } else if old[0] < new[0] && old[1] < new[1] {
                lang.tr("Both levels rose", "Les deux niveaux montent")
            } else {
                lang.tr("Levels by side", "Niveaux par côté")
            };
            return (title.into(), summary);
        }
    }
    let mut changed = ch.rows.iter().filter(|(_, from, to)| from != to);
    if let Some((name, from, to)) = changed.next()
        && changed.next().is_none()
        && from != "—"
        && to != "—"
        && b.map.is_none()
    {
        return (format!("{name} {from} → {to}"), String::new());
    }
    (ch.title.clone(), summary)
}

impl Presentation {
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
            ("Gain", fields.gain, a.gain, b.gain, true),
            (
                lang.tr("Ceiling", "Plafond"),
                fields.ceiling,
                a.ceiling,
                b.ceiling,
                false,
            ),
        ] {
            if active && let (Some(old), Some(new)) = (old, new) {
                let from = exact(lang, old);
                let to = exact(lang, new);
                changes.push(format!("{name} {from} → {to}"));
                pairs.push(Pair {
                    name,
                    from,
                    to,
                    setting: if gain {
                        Setting::Gain(old, new)
                    } else {
                        Setting::Ceiling
                    },
                });
            }
        }
        if fields.settings.mute
            && let (Some(old), Some(new)) = (a.mute, b.mute)
        {
            changes.push(
                if b.mute == Some(true) {
                    lang.tr("Mute turned on", "Sourdine activée")
                } else {
                    lang.tr("Mute turned off", "Sourdine désactivée")
                }
                .to_owned(),
            );
            pairs.push(Pair {
                name: lang.tr("Mute", "Sourdine"),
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
            let summary = if order_changed || channel.summary.is_empty() {
                [channel.title.as_str(), channel.summary.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            } else if a.map.is_none() && b.map.is_none() {
                format!(
                    "{} · {}",
                    channel.summary,
                    lang.tr("Positions unavailable", "Positions indisponibles")
                )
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
                lang.tr("Tracking interrupted", "Suivi interrompu"),
                lang.tr(
                    "Last values before the gap",
                    "Dernières valeurs avant l’interruption",
                ),
                a,
            ),
            (
                FieldChange::Resumed,
                lang.tr("Tracking resumed", "Suivi repris"),
                lang.tr(
                    "New references · any change during the gap cannot be dated",
                    "Nouvelles références · impossible de dater un éventuel changement pendant l’interruption",
                ),
                b,
            ),
        ] {
            let values = measurements(lang, c, status, levels);
            if !values.is_empty() {
                let affected = [
                    ("Gain", c.gain),
                    (lang.tr("Ceiling", "Plafond"), c.ceiling),
                    (lang.tr("Mute", "Sourdine"), c.mute),
                    (lang.tr("Channels", "Canaux"), c.channels),
                    ("Positions", c.map),
                ]
                .into_iter()
                .filter_map(|(name, change)| (change == status).then_some(name))
                .collect::<Vec<_>>();
                if fields.settings.tracking {
                    changes.push(format!("{title} · {}", affected.join(", ")));
                }
                tracking.push(Tracking {
                    resumed: status == FieldChange::Resumed,
                    title,
                    note,
                    values,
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
            context.caption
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
            let result = format!(
                "{} {}",
                lang.tr("Gain and ceiling at", "Gain et plafond à"),
                exact(lang, gain)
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
            title = lang
                .tr(
                    "Several settings changed together",
                    "Plusieurs réglages changent ensemble",
                )
                .into();
        } else if count > 1 {
            title = format!(
                "{count} {}",
                lang.tr("settings changed together", "réglages changent ensemble")
            );
        } else if let [pair] = pairs.as_slice() {
            title = match pair.setting {
                Setting::Mute(..) => main[0].clone(),
                Setting::Gain(a, b) => lang
                    .tr(
                        if a < b { "Gain rose" } else { "Gain fell" },
                        if a < b {
                            "Le gain monte"
                        } else {
                            "Le gain baisse"
                        },
                    )
                    .into(),
                Setting::Ceiling if a.ceiling < b.ceiling => {
                    lang.tr("Ceiling rose", "Le plafond monte").into()
                }
                Setting::Ceiling => lang.tr("Ceiling fell", "Le plafond baisse").into(),
            };
        }
        let mut explanation = String::new();
        if let Some(ch) = &channels {
            if channel_event {
                let (result, details) = channel_result(lang, ch, a, b);
                if main.is_empty() {
                    title = if result.contains(" → ") {
                        ch.title.clone()
                    } else {
                        result.clone()
                    };
                    main.push(result);
                    explanation = ch.note.clone();
                } else if order_changed || details.is_empty() {
                    notes.push(result);
                }
                if !details.is_empty() {
                    notes.push(details);
                }
                if a.map.is_none() && b.map.is_none() {
                    notes.push(
                        lang.tr("Positions unavailable", "Positions indisponibles")
                            .into(),
                    );
                }
            } else if !ch.summary.is_empty() {
                search.push_str(&format!(" {}", ch.summary));
                if (c.map == FieldChange::Resumed && c.channels == FieldChange::Unchanged)
                    || (c.channels == FieldChange::Resumed && c.map == FieldChange::Unchanged)
                {
                    notes.push(ch.summary.clone());
                }
            }
        }
        for event in tracking.iter().filter(|_| fields.settings.tracking) {
            let label = if let [name] = event.affected.as_slice() {
                format!("{} · {name}", event.title)
            } else {
                let description = if event.resumed {
                    lang.tr("readings available again", "mesures de nouveau disponibles")
                } else {
                    lang.tr("readings unavailable", "mesures indisponibles")
                };
                format!("{} {description}", event.affected.len())
            };
            if main.is_empty() {
                title = label.clone();
                main.push(label);
            } else {
                notes.push(label);
            }
        }
        if count == 0 && tracking.len() == 2 {
            title = lang
                .tr(
                    "Some readings stopped, others resumed",
                    "Certaines mesures s’interrompent, d’autres reprennent",
                )
                .into();
        }
        let notice_icon = if c.mute == FieldChange::Unchanged && b.mute == Some(true) {
            Some("audio-volume-muted-symbolic")
        } else if c.ceiling == FieldChange::Unchanged && b.ceiling == Some(0.) {
            Some("go-top-symbolic")
        } else {
            None
        };
        let held_mute = c.mute == FieldChange::Unchanged
            && b.mute == Some(true)
            && c.ceiling == FieldChange::Unchanged
            && b.ceiling == Some(0.);
        if notes.is_empty()
            && !context.caption.is_empty()
            && (fields.settings.mute || notice_icon.is_some())
        {
            if held_mute && c.gain == FieldChange::Changed {
                notes.push(
                    lang.tr(
                        "Mute remains on · Ceiling at 0×",
                        "Sourdine maintenue · Plafond à 0×",
                    )
                    .into(),
                );
            } else {
                notes.push(context.caption);
            }
        }
        // Compact only measurements also spelled out in the comparison.
        // Keep a single-field change and every tracking marker intact.
        let compact = if !fields.settings.tracking {
            if let [_, _, mute_pair] = pairs.as_slice()
                && let Setting::Mute(_, enabled) = mute_pair.setting
                && b.gain == b.ceiling
                && main.len() == 2
            {
                let mut caption = format!("{} · {}", main[0], mute(lang, Some(enabled)));
                if !notes.is_empty() {
                    caption.push_str(&format!("\n{}", notes.join(" · ")));
                }
                Some(caption)
            } else if let Some(ch) = &channels
                && pairs.is_empty()
                && ch.order.is_some()
            {
                let levels = ch
                    .rows
                    .iter()
                    .map(|(name, _, to)| format!("{name} {to}"))
                    .collect::<Vec<_>>()
                    .join(" · ");
                Some(format!("{}\n{levels}", ch.title))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(caption) = &compact {
            search.push_str(&format!(" {caption}"));
        }
        let mut summary = main.join(" · ");
        if !notes.is_empty() {
            summary.push('\n');
            summary.push_str(&notes.join(" · "));
        }
        search.push_str(&format!(" {} {}", context.detail, title));
        let missing = [
            ("Gain", c.gain, lang.tr("Unknown", "Inconnu")),
            (
                lang.tr("Ceiling", "Plafond"),
                c.ceiling,
                lang.tr("Unknown", "Inconnu"),
            ),
            (lang.tr("Mute", "Sourdine"), c.mute, state(lang, None)),
            (
                lang.tr("Channels", "Canaux"),
                c.channels,
                lang.tr("Unknown", "Inconnus"),
            ),
            ("Positions", c.map, lang.tr("Unknown", "Inconnues")),
        ]
        .into_iter()
        .filter_map(|(name, status, unknown)| {
            (status == FieldChange::Unknown).then_some((name, unknown))
        })
        .collect();
        let mut identical = measurements(lang, c, FieldChange::Unchanged, b);
        let diagram = channels.as_ref().is_some_and(|ch| ch.order.is_some());
        // The diagram contains both vectors. Recovered side labels describe
        // only the event reading, so preserve the common ranks separately.
        let recovered_sides = c.channels == FieldChange::Unchanged
            && matches!(c.map, FieldChange::Resumed | FieldChange::Baseline)
            && by_side(lang, b).is_some();
        if diagram || recovered_sides {
            identical.retain(|(name, _)| *name != lang.tr("Channels", "Canaux"));
        }
        let baseline = measurements(lang, c, FieldChange::Baseline, b);
        // A map can change on the same reception that the vector vanishes
        // or returns. Only compare levels when both references have them.
        let channels =
            channels.filter(|_| channel_event && a.channels.is_some() && b.channels.is_some());
        receipt.complete(lang, c, fields, diagram, recovered_sides);
        Self {
            title,
            summary,
            compact,
            receipt,
            missing,
            explanation,
            identical,
            baseline,
            pairs,
            channels,
            positions,
            tracking,
        }
    }
}

fn text(value: &str, classes: &[&str]) -> Label {
    Label::builder()
        .label(value)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.)
        .css_classes(classes)
        .build()
}

fn centered(value: &str, classes: &[&str]) -> Label {
    let label = text(value, classes);
    label.set_xalign(0.5);
    label.set_justify(gtk4::Justification::Center);
    label
}

fn block(tone: &str) -> Box {
    let area = Box::new(Orientation::Vertical, 2);
    area.add_css_class("vs-block");
    area.add_css_class(tone);
    area
}

fn heading(symbol: &str, title: &str) -> Box {
    let line = Box::new(Orientation::Horizontal, 5);
    line.add_css_class("vs-h-name");
    if !symbol.is_empty() {
        line.append(&gtk4::Image::from_icon_name(symbol));
    }
    line.append(&text(title, &[]));
    line
}

fn facts(items: &[(&str, String)]) -> gtk4::Grid {
    let grid = gtk4::Grid::builder()
        .row_spacing(5)
        .column_spacing(8)
        .build();
    for (i, (name, value)) in items.iter().enumerate() {
        let label = text(name, &[]);
        let value = text(value, &["heading", "numeric"]);
        value.set_selectable(true);
        value.set_hexpand(true);
        value.set_xalign(1.);
        value.set_justify(gtk4::Justification::Right);
        grid.attach(&label, 0, i as i32, 1, 1);
        grid.attach(&value, 1, i as i32, 1, 1);
    }
    grid
}

fn arrow() -> gtk4::Image {
    let arrow = gtk4::Image::from_icon_name("go-next-symbolic");
    arrow.add_css_class("vs-h-arrow");
    arrow
}

// Use a common linear scale for both readings. The marker always means 1×,
// independent of the mixing ceiling. Expand the scale for large gains.
fn gauge(value: f64, maximum: f64, tone: &str) -> gtk4::DrawingArea {
    let bar = gtk4::DrawingArea::builder()
        .content_height(10)
        .hexpand(true)
        .build();
    bar.add_css_class(tone);
    bar.set_accessible_role(gtk4::AccessibleRole::Presentation);
    bar.set_draw_func(move |area, cr, width, height| {
        let w = f64::from(width);
        let h = f64::from(height);
        let color = area.color();
        let rgb = (
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
        );
        for (fraction, alpha) in [(1., 0.18), (value / maximum, 1.)] {
            cr.set_source_rgba(rgb.0, rgb.1, rgb.2, alpha);
            cr.rectangle(0., (h - 4.) / 2., w * fraction, 4.);
            let _ = cr.fill();
        }
        cr.rectangle((w / maximum).floor(), 0., 2., h);
        let _ = cr.fill();
    });
    bar
}

// The same grid fractions align every row without setting a minimum
// width for a translated field, a long number or a channel label.
fn row(
    name: &impl IsA<gtk4::Widget>,
    left: &impl IsA<gtk4::Widget>,
    right: &impl IsA<gtk4::Widget>,
    changed: bool,
) -> gtk4::Grid {
    let grid = gtk4::Grid::builder().column_homogeneous(true).build();
    grid.add_css_class("vs-h-rule");
    grid.attach(name, 0, 0, 6, 1);
    grid.attach(left, 6, 0, 6, 1);
    if changed {
        grid.add_css_class("vs-h-change");
        grid.attach(&arrow(), 12, 0, 2, 1);
    } else {
        grid.attach(&Box::new(Orientation::Horizontal, 0), 12, 0, 2, 1);
    }
    grid.attach(right, 14, 0, 6, 1);
    grid
}

fn section(title: &str) -> Label {
    text(title, &["vs-h-stripe"])
}

fn value_label(value: &str, missing: bool) -> Label {
    let label = centered(value, &["numeric", "vs-h-level"]);
    label.set_selectable(true);
    if missing {
        label.add_css_class("vs-h-missing");
    }
    label
}

fn mute_image(enabled: bool) -> gtk4::Image {
    gtk4::Image::from_icon_name(if enabled {
        "audio-volume-muted-symbolic"
    } else {
        "audio-volume-high-symbolic"
    })
}

fn cell(
    value: &str,
    levels: Option<[f64; 2]>,
    new: bool,
    muted: Option<bool>,
    compact: bool,
) -> Box {
    let cell = Box::new(Orientation::Vertical, 2);
    cell.set_valign(gtk4::Align::Center);
    let line = Box::new(Orientation::Horizontal, 4);
    line.set_halign(gtk4::Align::Center);
    if !compact && let Some(enabled) = muted {
        line.append(&mute_image(enabled));
    }
    let label = value_label(value, value == "—");
    if new {
        label.add_css_class("vs-h-after");
    }
    if muted == Some(true) {
        line.add_css_class("vs-h-muted");
    }
    line.append(&label);
    cell.append(&line);
    if let Some([a, b]) = levels {
        cell.append(&gauge(
            if new { b } else { a },
            a.max(b).max(1.5),
            if new { "vs-h-after" } else { "vs-muted" },
        ));
    }
    cell
}

fn single(lang: Lang, name: &str, value: &str, missing: bool) -> Box {
    let line = Box::new(Orientation::Horizontal, 8);
    line.add_css_class("vs-h-rule");
    let field = text(name, &["vs-h-name"]);
    field.set_hexpand(true);
    line.append(&field);
    if !missing && name == lang.tr("Mute", "Sourdine") {
        let enabled = value == state(lang, Some(true));
        line.append(&mute_image(enabled));
        if enabled {
            line.add_css_class("vs-h-muted");
        }
    }
    let label = value_label(value, missing);
    label.set_xalign(1.);
    label.set_justify(gtk4::Justification::Right);
    line.append(&label);
    line
}

impl Presentation {
    fn append(&self, lang: Lang, body: &Box, compact: bool) {
        let symbol = match self.pairs.as_slice() {
            [pair] if self.channels.is_none() && self.positions.is_none() => match pair.setting {
                Setting::Gain(..) => "audio-volume-high-symbolic",
                Setting::Ceiling => "go-top-symbolic",
                Setting::Mute(_, true) => "audio-volume-muted-symbolic",
                Setting::Mute(_, false) => "audio-volume-high-symbolic",
            },
            [] if !self.tracking.is_empty() => "dialog-information-symbolic",
            [] => "audio-speakers-symbolic",
            _ => "view-grid-symbolic",
        };
        let title = Box::new(Orientation::Horizontal, 8);
        let icon = gtk4::Image::from_icon_name(symbol);
        icon.set_icon_size(gtk4::IconSize::Large);
        icon.add_css_class("vs-accent");
        title.append(&icon);
        title.append(&text(&self.title, &["vs-h-title"]));
        title.add_css_class("vs-h-heading");
        body.append(&title);

        let grid = Box::new(Orientation::Vertical, 0);
        grid.add_css_class("vs-h-matrix");
        let head = row(
            &text(lang.tr("Setting", "Réglage"), &[]),
            &centered(lang.tr("Before", "Avant"), &[]),
            &centered(lang.tr("After", "Après"), &[]),
            false,
        );
        head.add_css_class("vs-h-stripe");
        grid.append(&head);
        for pair in &self.pairs {
            let (levels, mutes) = match pair.setting {
                Setting::Gain(a, b) => (Some([a, b]), [None, None]),
                Setting::Mute(a, b) => (None, [Some(a), Some(b)]),
                Setting::Ceiling => (None, [None, None]),
            };
            grid.append(&row(
                &text(pair.name, &["heading"]),
                &cell(&pair.from, levels, false, mutes[0], compact),
                &cell(&pair.to, levels, true, mutes[1], compact),
                true,
            ));
        }
        let order = self.channels.as_ref().and_then(|ch| ch.order.as_ref());
        if let Some(order) = order {
            grid.append(&section(if order.same_ranks() {
                lang.tr("Received order · by index", "Ordre reçu · par rang")
            } else {
                lang.tr("Received order · by side", "Ordre reçu · par côté")
            }));
            grid.append(&order.diagram(lang));
        } else if let Some((a, b)) = &self.positions {
            grid.append(&row(
                &text("Positions", &["heading"]),
                &value_label(a, false),
                &cell(b, None, true, None, compact),
                true,
            ));
        }
        if let Some(ch) = &self.channels
            && !order.is_some_and(channels::Order::same_sides)
            && (self.positions.is_none() || ch.rows.iter().any(|(_, a, b)| a != b))
        {
            grid.append(&section(if ch.by_side {
                lang.tr("Channels", "Canaux")
            } else {
                lang.tr("Channels · by index", "Canaux · par rang")
            }));
            for (index, (name, a, b)) in ch.rows.iter().enumerate() {
                let field = Box::new(Orientation::Vertical, 0);
                field.set_valign(gtk4::Align::Center);
                field.append(&text(name, &["heading"]));
                if let Some(trend) = ch.trends[index] {
                    field.append(&text(trend, &["caption", "vs-muted"]));
                }
                let levels = ch.levels[index].filter(|_| ch.trends[index].is_some());
                if ch.unchanged(index) {
                    // Center one reading between Before and After, keeping
                    // the same gauge length as the neighbouring pairs.
                    let same = gtk4::Grid::builder().column_homogeneous(true).build();
                    same.add_css_class("vs-h-rule");
                    same.attach(&field, 0, 0, 6, 1);
                    same.attach(&Box::new(Orientation::Horizontal, 0), 6, 0, 4, 1);
                    same.attach(&cell(a, levels, false, None, compact), 10, 0, 6, 1);
                    same.attach(&Box::new(Orientation::Horizontal, 0), 16, 0, 4, 1);
                    grid.append(&same);
                    continue;
                }
                let changed = levels.is_some();
                grid.append(&row(
                    &field,
                    &cell(a, levels, false, None, compact),
                    &cell(b, levels, changed, None, compact),
                    changed,
                ));
            }
        }
        if !self.explanation.is_empty()
            && (order.is_some() || self.channels.as_ref().is_some_and(|ch| !ch.by_side))
        {
            grid.append(&text(&self.explanation, &["vs-muted", "vs-h-note"]));
        }
        for event in &self.tracking {
            let title = if event.affected.len() == 1 {
                event.title.to_owned()
            } else {
                let count = event.affected.len();
                match (lang, event.resumed) {
                    (Lang::Fr, false) => format!("Suivi interrompu pour {count} réglages"),
                    (Lang::Fr, true) => format!("Suivi repris pour {count} réglages"),
                    (Lang::En, false) => format!("Tracking interrupted for {count} settings"),
                    (Lang::En, true) => format!("Tracking resumed for {count} settings"),
                }
            };
            grid.append(&section(&title));
            if event.resumed {
                grid.append(&text(event.note, &["vs-muted", "vs-h-note"]));
            }
            for (field, value) in &event.values {
                let absent = if *field == lang.tr("Mute", "Sourdine") {
                    state(lang, None)
                } else if *field == lang.tr("Channels", "Canaux") {
                    lang.tr("Unknown", "Inconnus")
                } else if *field == "Positions" {
                    lang.tr("Unknown", "Inconnues")
                } else {
                    lang.tr("Unknown", "Inconnu")
                };
                let unknown = value_label(absent, true);
                let known = value_label(value, false);
                let (before, after) = if event.resumed {
                    (unknown, known)
                } else {
                    (known, unknown)
                };
                grid.append(&row(&text(field, &["vs-h-name"]), &before, &after, false));
            }
        }
        for (title, items) in [
            (
                lang.tr("New reference", "Nouvelle référence"),
                &self.baseline,
            ),
            (
                if self.identical.len() == 1 {
                    lang.tr("Unchanged setting", "Réglage inchangé")
                } else {
                    lang.tr("Unchanged settings", "Réglages inchangés")
                },
                &self.identical,
            ),
        ] {
            if !items.is_empty() {
                grid.append(&section(title));
                for (name, value) in items {
                    grid.append(&single(lang, name, value, false));
                }
            }
        }
        if !self.missing.is_empty() {
            grid.append(&section(
                lang.tr("Missing information", "Information manquante"),
            ));
            for (name, value) in &self.missing {
                grid.append(&single(lang, name, value, true));
            }
        }
        body.append(&grid);
    }
}

fn selectable(value: &str, classes: &[&str]) -> Label {
    let label = text(value, classes);
    label.set_selectable(true);
    label.set_valign(gtk4::Align::Start);
    label
}

enum Symbol {
    Calendar,
    Plug,
    Origin,
    Ear,
}

fn pictogram(symbol: Symbol) -> gtk4::DrawingArea {
    use std::f64::consts::{PI, TAU};
    let icon = gtk4::DrawingArea::builder()
        .accessible_role(gtk4::AccessibleRole::Presentation)
        .can_target(false)
        .valign(gtk4::Align::Start)
        .css_classes(["vs-h-symbol", "vs-muted"])
        .build();
    icon.set_draw_func(move |area, cr, width, height| {
        cr.scale(width as f64 / 24., height as f64 / 24.);
        cr.set_source_color(&area.color());
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        cr.set_line_join(gtk4::cairo::LineJoin::Round);
        cr.set_line_width(1.8);
        let line = |x, y, end_x, end_y| {
            cr.move_to(x, y);
            cr.line_to(end_x, end_y);
        };
        match symbol {
            Symbol::Calendar => {
                cr.rectangle(3., 5., 18., 16.);
                line(7.5, 3., 7.5, 7.);
                line(16.5, 3., 16.5, 7.);
                line(3., 10., 21., 10.);
                for (x, y) in [(7., 14.), (11.5, 14.), (16., 14.), (7., 17.5), (11.5, 17.5)] {
                    line(x, y, x + 1., y);
                }
            }
            Symbol::Plug => {
                line(9., 3., 9., 8.);
                line(15., 3., 15., 8.);
                line(5., 8., 19., 8.);
                cr.move_to(6.5, 8.);
                cr.arc_negative(12., 11., 5.5, PI, 0.);
                cr.line_to(17.5, 8.);
                line(12., 16.5, 12., 21.);
            }
            Symbol::Origin => {
                cr.arc(6., 18., 2.5, 0., TAU);
                cr.arc_negative(15., 15., 3., PI / 2., -PI / 2.);
                cr.line_to(13.5, 12.);
                cr.new_sub_path();
                cr.arc(7., 5.5, 3.3, PI, TAU + 0.91);
                cr.curve_to(7.8, 9.1, 7., 9.1, 7., 10.2);
                line(7., 12.9, 7.01, 12.9);
            }
            Symbol::Ear => {
                cr.arc(12., 9.5, 7.5, PI, TAU + 0.16);
                cr.curve_to(19., 14.4, 15., 15.4, 13.8, 18.8);
                cr.curve_to(12.6, 23., 6., 22.6, 6., 18.);
                cr.new_sub_path();
                cr.arc(12., 9.5, 4., PI, TAU + 0.23);
                cr.move_to(8., 9.5);
                cr.curve_to(8., 11.9, 11.1, 10.7, 11.1, 13.4);
                cr.curve_to(11.1, 14.5, 10.5, 15.2, 9.7, 15.7);
            }
        }
        let _ = cr.stroke();
    });
    icon
}

fn natural(label: &Label) -> i32 {
    label.measure(Orientation::Horizontal, -1).1
}

// The connector conveys order only. Keep the number labels in the normal
// focus and selection chain, with their captions immediately following.
fn connector(previous: Label, event: Label, gap: bool) -> gtk4::DrawingArea {
    let track = gtk4::DrawingArea::builder()
        .accessible_role(gtk4::AccessibleRole::Presentation)
        .can_target(false)
        .css_classes(["vs-muted"])
        .build();
    track.set_draw_func(move |area, cr, width, _| {
        use std::f64::consts::TAU;
        let x = natural(&previous) as f64 + 19.;
        let end = (width - natural(&event)) as f64 - 21.;
        if end - x < 48. {
            return;
        }
        let y = (previous.height() / 2) as f64 + 0.5;
        let mid = (x + end) / 2.;
        cr.set_source_color(&area.color());
        cr.set_line_width(1.);
        cr.move_to(x + 5., y);
        if gap {
            cr.line_to(mid - 13., y);
            cr.move_to(mid + 13., y);
        }
        cr.line_to(end - 9., y);
        let _ = cr.stroke();
        cr.set_line_width(2.);
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        cr.arc(x, y, 4.5, 0., TAU);
        if gap {
            for start in [mid - 5.5, mid + 0.5] {
                cr.move_to(start, y + 6.);
                cr.line_to(start + 5., y - 6.);
            }
        }
        let _ = cr.stroke();
        cr.set_source_color(&event.color());
        cr.arc(end, y, 5., 0., TAU);
        let _ = cr.fill();
        cr.set_line_width(1.);
        cr.arc(end, y, 8.5, 0., TAU);
        let _ = cr.stroke();
    });
    track
}

fn thread(lang: Lang, receipt: &super::Receipt) -> Box {
    use Orientation::{Horizontal, Vertical};
    let root = Box::new(Vertical, 14);
    root.set_margin_top(10);
    let band = Box::new(Vertical, 12);
    band.add_css_class("vs-h-band");
    let numbers = Box::new(Horizontal, 12);
    let number = |n| format!("{}\u{a0}{n}", lang.tr("No.", "Nº"));
    let reference = |n, caption| {
        let group = Box::new(Vertical, 3);
        let key = selectable(&number(n), &["numeric", "vs-h-key"]);
        let label = selectable(caption, &["vs-h-caption"]);
        group.append(&key);
        group.append(&label);
        group.set_hexpand(true);
        numbers.append(&group);
        (key, label)
    };
    let (previous, first) = reference(
        receipt.previous,
        lang.tr(
            "Previous reading for this playback",
            "Relevé précédent de ce flux",
        ),
    );
    let (event, last) = reference(
        receipt.event,
        lang.tr("Event reading", "Relevé de l’événement"),
    );
    event.add_css_class("vs-h-after");
    let track = connector(previous.clone(), event.clone(), receipt.gap());
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&numbers));
    overlay.add_overlay(&track);
    band.append(&overlay);
    let rule = gtk4::DrawingArea::builder()
        .accessible_role(gtk4::AccessibleRole::Presentation)
        .content_height(1)
        .css_classes(["vs-h-divider"])
        .build();
    band.append(&rule);
    let hint = lang.tr(
        "This window numbers observations for all playbacks in the order they arrive.",
        "Cette fenêtre numérote les observations de tous les flux dans l’ordre où elles arrivent.",
    );
    let why = selectable(hint, &["vs-muted"]);
    if receipt.gap() {
        let question = lang.tr("Why the gap?", "Pourquoi cet écart ?");
        why.set_markup(&format!("<b>{question}</b> {hint}"));
    }
    band.append(&why);
    root.append(&band);
    let facts = Box::new(Vertical, 9);
    let connection = number(receipt.connection);
    let entries = [
        (
            Symbol::Calendar,
            lang.tr("Event date", "Date de l’événement"),
            receipt.date.as_str(),
        ),
        (
            Symbol::Plug,
            lang.tr("Audio connection", "Connexion audio"),
            connection.as_str(),
        ),
        (
            Symbol::Origin,
            lang.tr("Origin of change", "Origine du changement"),
            lang.tr("Unknown", "Inconnue"),
        ),
    ]
    .map(|(symbol, name, value)| {
        let group = Box::new(Horizontal, 7);
        group.set_hexpand(true);
        let icon = pictogram(symbol);
        group.append(&icon);
        let pair = Box::new(Vertical, 3);
        let title = selectable(name, &["vs-muted"]);
        let data = selectable(value, &["numeric", "vs-h-name"]);
        pair.append(&title);
        pair.append(&data);
        pair.set_hexpand(true);
        group.append(&pair);
        facts.append(&group);
        (icon, pair, title, data)
    });
    root.append(&facts);

    let mut extras = Vec::new();
    for extra in &receipt.supplemental {
        let group = Box::new(Vertical, 6);
        group.add_css_class("vs-h-extra");
        let name = selectable(extra.name, &["vs-h-name"]);
        group.append(&name);
        if let Some(after) = &extra.event {
            for (n, value) in [(receipt.previous, &extra.previous), (receipt.event, after)] {
                let row = Box::new(Vertical, 3);
                let key = selectable(&number(n), &["numeric", "vs-muted"]);
                let data = selectable(value, &["numeric"]);
                row.append(&key);
                row.append(&data);
                group.append(&row);
                extras.push((row, key, data));
            }
        } else {
            let data = selectable(&extra.previous, &["numeric"]);
            group.append(&data);
            extras.push((group.clone(), name, data));
        }
        root.append(&group);
    }

    // The rule spans the available text area. Measure the actual translated
    // labels and numbers, then reflow in place after allocation, keeping focus.
    let reflow = std::rc::Rc::new(move |width: i32| {
        let keys = natural(&previous) + natural(&event);
        let groups = natural(&previous).max(natural(&first)) + natural(&event).max(natural(&last));
        let stacked = width < (keys + 88).max(groups + numbers.spacing());
        numbers.set_orientation(if stacked { Vertical } else { Horizontal });
        for label in [&event, &last] {
            label.set_xalign(if stacked { 0. } else { 1. });
        }
        track.set_visible(!stacked);
        let icon_space = entries[0].0.measure(Horizontal, -1).1 + 7;
        let required = entries
            .iter()
            .map(|(_, _, name, data)| natural(name).max(natural(data)) + icon_space)
            .sum::<i32>();
        let columns = width >= required + 2 * facts.spacing();
        facts.set_orientation(if columns { Horizontal } else { Vertical });
        let align = |pair: &Box, name: &Label, data: &Label, available: i32| {
            let row = available >= natural(name) + natural(data) + 12;
            pair.set_orientation(if row { Horizontal } else { Vertical });
            data.set_hexpand(row);
            data.set_xalign(if row { 1. } else { 0. });
        };
        for (_, pair, name, data) in &entries {
            align(
                pair,
                name,
                data,
                if columns {
                    0
                } else {
                    facts.width() - icon_space
                },
            );
        }
        for (pair, name, data) in &extras {
            align(pair, name, data, facts.width());
        }
    });
    rule.connect_resize(move |rule, _, _| {
        let weak = rule.downgrade();
        let reflow = reflow.clone();
        gtk4::glib::idle_add_local_once(move || {
            if let Some(rule) = weak.upgrade() {
                reflow(rule.width());
            }
        });
    });
    root
}

pub(super) struct Inspector {
    pub root: Box,
    body: Box,
    selected: Cell<Option<(Key, Fields, bool)>>,
    pub(super) technical: Expander,
    footnote: Label,
    ear: gtk4::DrawingArea,
}

impl Inspector {
    pub fn new() -> Self {
        let root = Box::new(Orientation::Vertical, 10);
        root.set_widget_name("history-inspector");
        root.set_margin_start(12);
        root.set_margin_end(12);
        root.set_margin_top(10);
        root.set_margin_bottom(12);
        let body = Box::new(Orientation::Vertical, 5);
        body.add_css_class("vs-h-card");
        body.add_css_class("vs-h-body");
        let technical = Expander::new(None);
        technical.set_widget_name("history-technical");
        technical.add_css_class("vs-h-card");
        technical.add_css_class("vs-h-disclosure");
        root.append(&body);
        root.append(&technical);
        let footnote = text("", &["vs-muted"]);
        let footer = Box::new(Orientation::Horizontal, 9);
        footer.add_css_class("vs-h-foot");
        let ear = pictogram(Symbol::Ear);
        footer.append(&ear);
        footer.append(&footnote);
        root.append(&footer);
        Self {
            root,
            body,
            selected: Cell::new(None),
            technical,
            footnote,
            ear,
        }
    }

    pub fn set_light(&self, light: bool) {
        self.selected.set(None);
        self.root.set_spacing(if light { 0 } else { 10 });
    }

    pub fn clear(&self) {
        while let Some(child) = self.body.first_child() {
            self.body.remove(&child);
        }
        self.technical.set_child(None::<&gtk4::Widget>);
        self.selected.set(None);
    }

    pub fn show(&self, lang: Lang, record: &Record, light: bool, narrow: bool) -> bool {
        let compact = narrow;
        if self.selected.get() == Some((record.key, record.fields, compact)) {
            return false;
        }
        let reflow = self
            .selected
            .get()
            .is_some_and(|(key, fields, _)| key == record.key && fields == record.fields);
        if reflow {
            while let Some(child) = self.body.first_child() {
                self.body.remove(&child);
            }
        } else {
            self.clear();
        }
        self.ear.set_visible(record.presentation.is_some());
        let [_, id, title, summary] = &record.cells;
        self.selected
            .set(Some((record.key, record.fields, compact)));
        self.technical.set_visible(record.imported.is_none());
        if let Some(archive) = &record.imported {
            let source = heading(
                "document-open-symbolic",
                lang.tr(
                    "Imported at startup · Origin unknown",
                    "Importé au démarrage · Origine inconnue",
                ),
            );
            source.add_css_class("vs-accent");
            self.body.append(&source);
            self.body.append(&text(title, &["title-2", "vs-h-title"]));
            let key = text(&archive.key, &["monospace"]);
            key.set_selectable(true);
            self.body.append(&key);
            let values = block("vs-wash");
            values.append(&facts(&[
                (
                    lang.tr("Historical gain", "Gain historique"),
                    archive.gain.clone(),
                ),
                (lang.tr("Mute", "Sourdine"), archive.mute.into()),
            ]));
            self.body.append(&values);
            self.footnote.set_text(lang.tr(
                "This entry has no time or playback number. Its key cannot tie it to a playback in this window.",
                "Cette entrée ne donne ni l’heure ni le numéro d’un flux. Sa clé ne permet pas de la rattacher à un flux de cette fenêtre."
            ));
            return true;
        }
        let source = heading(
            if record.fields.path {
                "network-wired-symbolic"
            } else {
                ""
            },
            &format!("{title}  ·  {id}"),
        );
        source.add_css_class("vs-h-source");
        self.body.append(&source);
        if !reflow {
            let contents = if let Some(presentation) = &record.presentation {
                thread(lang, &presentation.receipt)
            } else {
                let contents = Box::new(Orientation::Vertical, 6);
                contents.set_margin_top(8);
                let label = selectable(&record.details, &["numeric"]);
                label.set_widget_name("history-readings");
                contents.append(&label);
                contents
            };
            self.technical.set_child(Some(&contents));
        }
        if let Some(presentation) = &record.presentation {
            presentation.append(lang, &self.body, compact);
            self.technical
                .set_label(Some(lang.tr("Reception details", "Détails de réception")));
            self.footnote.set_text(lang.tr(
                "These settings do not measure what you hear.",
                "Ces réglages ne mesurent pas le volume entendu.",
            ));
            return true;
        } else {
            let title = Box::new(
                if light {
                    Orientation::Vertical
                } else {
                    Orientation::Horizontal
                },
                5,
            );
            let mut parts = summary.lines();
            for (index, part) in parts.by_ref().take(2).enumerate() {
                if !light && index == 1 && record.link_states.len() == 2 {
                    title.append(&gtk4::Separator::new(Orientation::Vertical));
                }
                title.append(&text(
                    part,
                    if !light {
                        &["title-3"]
                    } else if index == 0 {
                        &["vs-muted", "heading"]
                    } else {
                        &["vs-h-title"]
                    },
                ));
            }

            self.body.append(&title);
            for note in parts {
                self.body.append(&text(note, &["vs-muted"]));
            }
            self.technical
                .set_label(Some(lang.tr("Direct links", "Liaisons directes")));
            match record.link_states.as_slice() {
                [before, after] => {
                    let row = Box::new(
                        if light {
                            Orientation::Vertical
                        } else {
                            Orientation::Horizontal
                        },
                        5,
                    );
                    for (index, (caption, state)) in [
                        (lang.tr("Before", "Avant"), before),
                        (lang.tr("After", "Après"), after),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if index == 1 {
                            row.append(&if light {
                                gtk4::Image::from_icon_name("go-down-symbolic")
                            } else {
                                arrow()
                            });
                        }
                        let column = block(if index == 0 { "vs-wash" } else { "vs-mint" });
                        column.set_hexpand(true);
                        column.append(&heading("", caption));
                        column.append(&text(state, &[]));
                        row.append(&column);
                    }
                    self.body.append(&row);
                }
                [state] => {
                    let group = block("vs-mint");
                    group.append(&heading(
                        "object-select-symbolic",
                        lang.tr("Observed at resumption", "Observé à la reprise"),
                    ));
                    group.append(&text(state, &[]));
                    self.body.append(&group);
                }
                _ => {
                    let group = block("vs-amber");
                    group.append(&heading(
                        "dialog-warning-symbolic",
                        lang.tr(
                            "The complete set of links is unknown.",
                            "La liste complète des liaisons est inconnue.",
                        ),
                    ));
                    self.body.append(&group);
                }
            }
        }
        if light {
            self.footnote.set_text(lang.tr(
                "These readings cannot identify who changed the settings or what was audible.",
                "Ces relevés ne disent ni qui a changé les réglages ni ce qu’on entend.",
            ));
            return true;
        }
        self.footnote.set_text(lang.tr(
            "These readings describe the selected event. See Home for current settings. They cannot establish audibility or who made a change.",
            "Ces relevés décrivent l’événement sélectionné. Consultez l’accueil pour les réglages actuels. Ils ne disent ni ce qu’on entend ni qui les a modifiés."
        ));
        true
    }
}
