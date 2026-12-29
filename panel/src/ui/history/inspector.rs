//! Render only comparisons made by the observer. Missing readings and new
//! references are separate from changes, even on a mixed reception.
use super::{Fields, Lang, Record, channels, exact, mute};
use gtk4::{Box, Expander, Label, Orientation, glib, pango, prelude::*};
use volume_scout_observer::{Comparison, FieldChange, Levels};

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
    title: String,
    pub(super) context: String,
    pub(super) identical: Vec<String>,
    pairs: Vec<Pair>,
    channels: Option<channels::Channels>,
    positions: Option<(String, String)>,
    tracking: Vec<(&'static str, String)>,
    references: (u64, u64),
}

fn state(lang: Lang, muted: Option<bool>) -> &'static str {
    match muted {
        Some(true) => lang.tr("On", "Oui"),
        Some(false) => lang.tr("Off", "Non"),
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

fn tracking_values(
    lang: Lang,
    c: &Comparison,
    change: FieldChange,
    levels: &Levels,
) -> Vec<String> {
    let mut values = Vec::new();
    for (name, field, value) in [
        ("Gain", c.gain, levels.gain),
        (lang.tr("Ceiling", "Plafond"), c.ceiling, levels.ceiling),
    ] {
        if field == change
            && let Some(value) = value
        {
            values.push(format!("{name} {}", exact(lang, value)));
        }
    }
    if c.mute == change {
        values.push(mute(lang, levels.mute).into());
    }
    if c.channels == change
        && let Some(vector) = &levels.channels
    {
        let vector = vector
            .iter()
            .map(|v| exact(lang, *v))
            .collect::<Vec<_>>()
            .join(" · ");
        values.push(format!("{}  {vector}", lang.tr("Channels", "Canaux")));
    }
    if c.map == change
        && let Some(map) = &levels.map
    {
        values.push(format!(
            "Positions  {}",
            map.join(" · ").replace(char::is_control, " ")
        ));
    }
    values
}

impl Presentation {
    pub(super) fn new(lang: Lang, c: &Comparison, fields: Fields, search: &mut String) -> Self {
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
        if fields.settings.tracking {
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
                let values = tracking_values(lang, c, status, levels);
                if !values.is_empty() {
                    let fields = [
                        ("Gain", c.gain),
                        (lang.tr("Ceiling", "Plafond"), c.ceiling),
                        (lang.tr("Mute", "Sourdine"), c.mute),
                        (lang.tr("Channels", "Canaux"), c.channels),
                        ("Positions", c.map),
                    ]
                    .into_iter()
                    .filter_map(|(name, change)| (change == status).then_some(name))
                    .collect::<Vec<_>>();
                    changes.push(format!("{title} · {}", fields.join(", ")));
                    tracking.push((title, format!("{note}\n{}", values.join("\n"))));
                }
            }
        }
        let title = if changes.len() > 1 && tracking.is_empty() {
            lang.tr(
                "Several settings changed together",
                "Plusieurs réglages changent ensemble",
            )
            .to_owned()
        } else if pairs.is_empty()
            && tracking.is_empty()
            && let Some(channel) = &channels
        {
            channel.title.clone()
        } else {
            changes.first().cloned().unwrap_or_default()
        };
        let context = unchanged(lang, c);
        let mut summary = changes.join(" · ");
        if !fields.settings.map
            && !fields.settings.channels
            && c.map == FieldChange::Resumed
            && let Some(channel) = &channels
            && !channel.summary.is_empty()
        {
            summary.push_str(&format!("\n{}", channel.summary));
        }
        if changes.len() == 1
            && !context.caption.is_empty()
            && (fields.settings.mute || b.mute == Some(true) || b.ceiling == Some(0.))
        {
            summary.push('\n');
            summary.push_str(&context.caption);
            // Keep searches for the former compact wording working.
            search.push(' ');
            search.push_str(&context.previous_caption);
        }
        Self {
            title,
            summary,
            context: context.detail,
            identical: tracking_values(lang, c, FieldChange::Unchanged, b),
            pairs,
            channels,
            positions,
            tracking,
            references: (before.received, c.after.received),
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

fn compare_row(left: &str, middle: &str, right: &str, header: bool) -> Box {
    let row = Box::new(Orientation::Horizontal, 4);
    row.set_homogeneous(true);
    for (index, value) in [left, middle, right].into_iter().enumerate() {
        let cell = text(
            value,
            if header {
                &["caption", "dim-label"]
            } else if index == 1 {
                &["heading"]
            } else {
                &["title-3", "numeric"]
            },
        );
        cell.set_xalign(0.5);
        cell.set_justify(gtk4::Justification::Center);
        if !header && index == 2 && left != right {
            cell.add_css_class("accent");
        }
        row.append(&cell);
    }
    row
}

fn block(tone: &str) -> Box {
    let area = Box::new(Orientation::Vertical, 4);
    area.add_css_class("vs-block");
    area.add_css_class(tone);
    area
}

// Use a common linear scale for both readings. The marker always means 1×,
// independent of the mixing ceiling. Expand the scale for large gains.
fn gauge(value: f64, maximum: f64) -> gtk4::DrawingArea {
    let bar = gtk4::DrawingArea::builder()
        .content_height(10)
        .hexpand(true)
        .build();
    bar.add_css_class("accent");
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

impl Pair {
    fn widget(&self) -> Box {
        let tone = match self.setting {
            Setting::Gain(..) => "vs-gain",
            Setting::Mute(..) => "vs-mute",
            Setting::Ceiling => "vs-ceiling",
        };
        let group = block(tone);
        group.append(&compare_row(&self.from, self.name, &self.to, false));
        let visuals = Box::new(Orientation::Horizontal, 4);
        visuals.set_homogeneous(true);
        let arrow = gtk4::Image::from_icon_name("go-next-symbolic");
        match self.setting {
            Setting::Gain(a, b) => {
                let maximum = a.max(b).max(1.5);
                visuals.append(&gauge(a, maximum));
                visuals.append(&arrow);
                visuals.append(&gauge(b, maximum));
            }
            Setting::Mute(a, b) => {
                let icon = |muted| {
                    gtk4::Image::from_icon_name(if muted {
                        "audio-volume-muted-symbolic"
                    } else {
                        "audio-volume-high-symbolic"
                    })
                };
                visuals.append(&icon(a));
                visuals.append(&arrow);
                visuals.append(&icon(b));
            }
            Setting::Ceiling => return group,
        }
        group.append(&visuals);
        group
    }
}

impl Presentation {
    fn append(&self, lang: Lang, body: &Box) {
        body.append(&text(&self.title, &["title-2"]));
        if !self.context.is_empty() {
            let context = text(&self.context, &["heading", "vs-mute", "vs-block"]);
            body.append(&context);
        }
        let (a, b) = self.references;
        let grid = Box::new(Orientation::Vertical, 6);
        grid.append(&compare_row(
            &format!("{} {a}", lang.tr("Before", "Avant")),
            lang.tr("Reception", "Réception"),
            &format!("{} {b}", lang.tr("After", "Après")),
            true,
        ));
        for pair in &self.pairs {
            grid.append(&pair.widget());
        }
        if let Some(channel) = &self.channels {
            let group = block("vs-channels");
            if channel.title != self.title {
                group.append(&text(&channel.title, &["heading"]));
            }
            for (i, ((name, from, to), trend)) in
                channel.rows.iter().zip(&channel.trends).enumerate()
            {
                if i > 0 {
                    group.append(&gtk4::Separator::new(Orientation::Horizontal));
                }
                group.append(&compare_row(from, name, to, false));
                if let Some(label) = trend {
                    let indication = text(label, &["caption"]);
                    indication.set_xalign(0.5);
                    group.append(&indication);
                }
            }
            if let Some((from, to)) = &self.positions {
                group.append(&compare_row(from, "Positions", to, false));
            }
            if !channel.note.is_empty() {
                group.append(&text(&channel.note, &["caption"]));
            }
            grid.append(&group);
        }
        body.append(&grid);
        for (title, note) in &self.tracking {
            let group = block("vs-tracking");
            if *title != self.title {
                group.append(&text(title, &["heading"]));
            }
            group.append(&text(note, &[]));
            body.append(&group);
        }
    }
}

pub(super) struct Inspector {
    pub root: Box,
    body: Box,
    order: Expander,
    identical: Expander,
    details: Label,
    technical: Expander,
    footnote: Label,
}

impl Inspector {
    pub fn new(lang: Lang) -> Self {
        let root = Box::new(Orientation::Vertical, 10);
        root.set_widget_name("history-inspector");
        root.set_margin_start(12);
        root.set_margin_end(12);
        root.set_margin_top(10);
        root.set_margin_bottom(12);
        let body = Box::new(Orientation::Vertical, 8);
        let details = text("", &["caption"]);
        details.set_selectable(true);
        details.set_widget_name("history-readings");
        details.set_margin_top(8);
        let order = Expander::new(Some(lang.tr("See received order", "Voir l’ordre reçu")));
        order.set_widget_name("history-order");
        let identical = Expander::new(None);
        identical.set_widget_name("history-identical");
        let technical = Expander::new(Some(lang.tr("Technical readings", "Relevés techniques")));
        technical.set_widget_name("history-technical");
        technical.set_child(Some(&details));
        root.append(&body);
        root.append(&order);
        root.append(&identical);
        root.append(&gtk4::Separator::new(Orientation::Horizontal));
        root.append(&technical);
        let footnote = text("", &["caption", "dim-label"]);
        root.append(&footnote);
        Self {
            root,
            body,
            order,
            identical,
            details,
            technical,
            footnote,
        }
    }

    pub fn clear(&self) {
        while let Some(child) = self.body.first_child() {
            self.body.remove(&child);
        }
        for expander in [&self.order, &self.identical] {
            expander.set_child(None::<&gtk4::Widget>);
            expander.set_visible(false);
        }
        self.details.set_text("");
    }

    pub fn show(&self, lang: Lang, record: &Record) -> bool {
        if self.details.text() == record.details {
            return false;
        }
        self.clear();
        let [_, id, title, summary] = &record.cells;
        self.details.set_text(&record.details);
        self.technical.set_visible(record.imported.is_none());
        if let Some(archive) = &record.imported {
            self.body.append(&text(
                lang.tr(
                    "Imported at startup · Origin unknown",
                    "Importé au démarrage · Origine inconnue",
                ),
                &["caption", "dim-label"],
            ));
            self.body.append(&text(title, &["title-2"]));
            let key = text(&archive.key, &["monospace"]);
            key.set_selectable(true);
            self.body.append(&key);
            let facts = block("vs-ceiling");
            for (name, value) in [
                (
                    lang.tr("Historical gain", "Gain historique"),
                    archive.gain.as_str(),
                ),
                (lang.tr("Mute", "Sourdine"), archive.mute),
            ] {
                let line = Box::new(Orientation::Horizontal, 8);
                let label = text(name, &[]);
                label.set_hexpand(true);
                line.append(&label);
                let value = text(value, &["heading"]);
                value.set_selectable(true);
                line.append(&value);
                facts.append(&line);
            }
            self.body.append(&facts);
            self.footnote.set_text(lang.tr(
                "This entry has no time or playback number. Its key cannot tie it to a playback in this window.",
                "Cette entrée ne donne ni l’heure ni le numéro d’un flux. Sa clé ne permet pas de la rattacher à un flux de cette fenêtre."
            ));
            return true;
        }
        self.body.append(&text(
            &format!("{title}  ·  {id}"),
            &["heading", "dim-label"],
        ));
        if let Some(presentation) = &record.presentation {
            presentation.append(lang, &self.body);
            if let Some(order) = presentation
                .channels
                .as_ref()
                .and_then(|channel| channel.order.as_ref())
            {
                self.order.set_child(Some(&order.widget(lang)));
                self.order.set_visible(true);
            }
            let same = &presentation.identical;
            if !same.is_empty() {
                self.identical.set_label(Some(&format!(
                    "{} ({})",
                    lang.tr("Unchanged settings", "Réglages identiques"),
                    same.len()
                )));
                let group = block("vs-ceiling");
                for item in same {
                    group.append(&text(item, &[]));
                }
                self.identical.set_child(Some(&group));
                self.identical.set_visible(true);
            }
            // Keep a selectable transcript of both complete readings, including
            // optional software levels and the original channel order.
            let markup = record
                .details
                .lines()
                .map(|line| {
                    let escaped = glib::markup_escape_text(line);
                    if line.starts_with(lang.tr("Before ·", "Avant ·"))
                        || line.starts_with(lang.tr("After ·", "Après ·"))
                    {
                        format!("<b>{escaped}</b>")
                    } else {
                        escaped.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            self.details.set_markup(&markup);
            self.technical
                .set_label(Some(lang.tr("Technical readings", "Relevés techniques")));
        } else {
            self.body.append(&text(summary, &["title-3"]));
            self.technical
                .set_label(Some(lang.tr("Direct links", "Liaisons directes")));
            self.technical.set_expanded(true);
        }
        self.footnote.set_text(lang.tr(
            "These readings describe the selected event. See Home for current settings. They cannot establish audibility or who made a change.",
            "Ces relevés décrivent l’événement sélectionné. Consultez l’accueil pour les réglages actuels. Ils ne disent ni ce qu’on entend ni qui les a modifiés."
        ));
        true
    }
}
