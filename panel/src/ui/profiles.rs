//! Read-only view of the catalog's last complete, filtered profile scan.
mod lookup;
#[cfg(test)]
mod tests;

use super::{SendCommand, scroll};
use crate::{
    backend::{Command, Update},
    i18n::Lang,
    model::{App, Snapshot},
};
use gtk4::{
    Adjustment, Box, Button, FlowBox, Label, Orientation, ScrolledWindow, SearchEntry,
    SelectionMode, Separator, ToggleButton,
    glib::{self, Unichar},
    pango,
    prelude::*,
};
use libadwaita::{self as adw, prelude::BreakpointBinExt};
use lookup::{Origin, typed_key, visible};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use volume_scout_core::{
    ApplicationId, IdentityId, PlaybackId, ProfileKey, ProfileScope, ProfileStatus, SavedProfile,
};

pub(super) struct Profiles {
    pub(super) root: Box,
    refresh: Button,
    status: Label,
    view: Rc<View>,
    context: Option<(Option<ApplicationId>, Option<PlaybackId>)>,
    global_query: String,
    global_position: Adjustment,
}

struct View {
    lang: Lang,
    scroll: ScrolledWindow,
    search: SearchEntry,
    context: Box,
    title: Label,
    reason: Label,
    choices: FlowBox,
    count: Label,
    list: Box,
    note: Label,
    narrow: Cell<bool>,
    origin: RefCell<Option<Origin>>,
    rows: RefCell<Vec<Row>>,
}

impl Profiles {
    pub(super) fn new(lang: Lang, send: SendCommand) -> Self {
        let root = Box::new(Orientation::Vertical, 0);
        let page = Box::new(Orientation::Vertical, 10);
        let line = Box::new(Orientation::Horizontal, 8);
        let heading = label(lang.tr("Saved settings", "Réglages mémorisés"));
        heading.add_css_class("title-3");
        heading.set_hexpand(true);
        let refresh = Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some(lang.refresh()));
        refresh.set_valign(gtk4::Align::Center);
        refresh.set_sensitive(false);
        refresh.connect_clicked(move |button| {
            button.set_sensitive(false);
            send(Command::Refresh);
        });
        line.append(&heading);
        line.append(&refresh);
        page.append(&line);

        let summary = Box::new(Orientation::Vertical, 4);
        summary.append(&label(lang.tr(
            "Your audio system can reuse saved settings when playback starts. Several applications can share a setting.",
            "Votre système audio peut réutiliser un réglage au début d’une lecture. Plusieurs applications peuvent partager le même réglage.",
        )));
        let status = label("");
        status.add_css_class("caption");
        summary.append(&status);
        page.append(&summary);

        let context = Box::new(Orientation::Vertical, 0);
        context.add_css_class("card");
        context.set_visible(false);
        let body = inset_box(Orientation::Vertical);
        let title = label("");
        title.add_css_class("heading");
        let reason = label("");
        reason.add_css_class("caption");
        let choices = FlowBox::builder()
            .selection_mode(SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(4)
            .build();
        body.append(&title);
        body.append(&reason);
        body.append(&choices);
        context.append(&body);
        page.append(&context);

        let search = SearchEntry::builder()
            .placeholder_text(lang.tr("Name, ID, role or key", "Nom, identifiant, rôle ou clé"))
            .build();
        search.connect_stop_search(|entry| entry.set_text(""));
        page.append(&search);
        let count = label("");
        count.add_css_class("caption");
        page.append(&count);
        let list = Box::new(Orientation::Vertical, 10);
        page.append(&list);
        let note = label(lang.tr(
            "Levels follow file order. Channel positions are unknown.",
            "Les niveaux suivent l’ordre du fichier. Les positions des canaux sont inconnues.",
        ));
        note.add_css_class("caption");

        page.append(&note);

        // Scroll the explanations and controls too, even with a long list of criteria.
        let scroll = scroll(&page);
        let global_position = scroll.vadjustment();
        let adaptive = adw::BreakpointBin::builder()
            .child(&scroll)
            .vexpand(true)
            .height_request(140)
            .width_request(260)
            .build();
        adaptive.add_breakpoint(adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            620.,
            adw::LengthUnit::Sp,
        )));
        root.append(&adaptive);
        let view = Rc::new(View {
            lang,
            scroll,
            search,
            context,
            title,
            reason,
            choices,
            count,
            list,
            note,
            narrow: Cell::new(false),
            origin: RefCell::default(),
            rows: RefCell::default(),
        });
        let weak = Rc::downgrade(&view);
        adaptive.connect_current_breakpoint_notify(move |bin| {
            if let Some(view) = weak.upgrade() {
                view.narrow.set(bin.current_breakpoint().is_some());
                for row in view.rows.borrow().iter() {
                    row.layout(view.narrow.get());
                }
            }
        });
        let weak = Rc::downgrade(&view);
        view.search.connect_changed(move |entry| {
            if let Some(view) = weak.upgrade() {
                view.filter();
                // A long list of criteria may put the entry below the first
                // page. Keep it in view instead of scrolling to the header.
                if entry.state_flags().contains(gtk4::StateFlags::FOCUS_WITHIN)
                    && let Some(bounds) = entry.compute_bounds(&view.scroll)
                {
                    let position = view.scroll.vadjustment();
                    let top = position.value() + f64::from(bounds.y());
                    position.clamp_page(top, top + f64::from(bounds.height()));
                }
            }
        });
        view.filter();
        Self {
            root,
            refresh,
            status,
            view,
            context: None,
            global_query: String::new(),
            global_position,
        }
    }

    pub(super) fn show_context(
        &mut self,
        update: &Update,
        app: Option<ApplicationId>,
        opening: Option<PlaybackId>,
    ) {
        if self.context.is_none() {
            self.global_query = self.view.search.text().into();
        }
        self.context = Some((app, opening));
        self.view
            .scroll
            .set_vadjustment(Some(&Adjustment::default()));
        let origin = Origin::resolve(self.view.lang, &update.snapshot, app, opening);
        let query = origin.initial_query(visible(&update.snapshot, update.history_failed));
        self.view.set_origin(Some(origin));
        self.view.search.set_text(&query);
        self.update(update);
    }

    pub(super) fn clear_context(&mut self) {
        if self.context.take().is_some() {
            self.view.set_origin(None);
            self.view.search.set_text(&self.global_query);
            self.view
                .scroll
                .set_vadjustment(Some(&self.global_position));
        }
    }

    pub(super) fn update(&mut self, update: &Update) {
        let view = &self.view;
        let data = &update.snapshot;
        self.refresh.set_sensitive(!update.scanning);
        // The panel's shared notice already displays the line or file error.
        let status = scan_status(view.lang, data, update.history_failed, update.scanning);
        if self.status.text() != status {
            self.status.set_text(&status);
            if update.history_failed || data.freshness == ProfileStatus::Stale {
                self.status.add_css_class("warning");
            } else {
                self.status.remove_css_class("warning");
            }
        }
        if let Some((app, opening)) = self.context {
            view.set_origin(Some(Origin::resolve(view.lang, data, app, opening)));
        }
        let profiles = visible(data, update.history_failed);
        let mut rows = view.rows.borrow_mut();
        if rows.len() == profiles.len()
            && rows.iter().zip(profiles).all(|(row, (profile, owner))| {
                &row.profile == profile
                    && row.source == attribution(view.lang, profile, *owner, &data.apps)
            })
        {
            return;
        }
        for row in rows.drain(..) {
            view.list.remove(&row.card);
        }
        for (profile, owner) in profiles {
            let source = attribution(view.lang, profile, *owner, &data.apps);
            let row = Row::new(view.lang, profile, source);
            row.layout(view.narrow.get());
            view.list.append(&row.card);
            rows.push(row);
        }
        drop(rows);
        view.filter();
    }
}

fn scan_status(lang: Lang, data: &Snapshot, hidden: bool, scanning: bool) -> String {
    let message = if hidden {
        lang.tr(
            "Settings hidden. Restart after fixing the history file so hidden keys can be checked.",
            "Réglages masqués. Corrigez l’historique et redémarrez pour vérifier les clés à masquer.",
        )
    } else {
        match data.freshness {
            ProfileStatus::Unknown => lang.tr(
                "No complete scan available",
                "Aucun relevé complet disponible",
            ),
            ProfileStatus::Stale => lang.tr(
                "Outdated · Showing the last complete scan",
                "Données périmées · Dernier relevé complet conservé",
            ),
            ProfileStatus::Current => lang.tr("Last complete scan", "Dernier relevé complet"),
        }
    };
    let mut result = String::new();
    if scanning {
        result.push_str(lang.tr("Refreshing… · ", "Actualisation… · "));
    }
    result.push_str(message);
    if !hidden && data.freshness != ProfileStatus::Unknown && data.profiles.is_empty() {
        result.push_str(lang.tr(" · No visible settings", " · Aucun réglage visible"));
    }
    result
}

impl View {
    fn set_origin(&self, next: Option<Origin>) {
        if *self.origin.borrow() == next {
            return;
        }
        // If the opening closes, do not silently broaden its exact match into
        // a substring search. A free query remains the user's own search.
        let query = self.search.text();
        let was_exact = self
            .origin
            .borrow()
            .as_ref()
            .is_some_and(|o| o.exact(&query).is_some());
        self.context.set_visible(next.is_some());
        while let Some(child) = self.choices.child_at_index(0) {
            self.choices.remove(&child);
        }
        if let Some(origin) = &next {
            self.title.set_text(&origin.title);
            for key in &origin.keys {
                let (kind, value) = match key {
                    ProfileKey::AppName(v) => (self.lang.tr("Name", "Nom"), v),
                    ProfileKey::AppId(v) => (self.lang.tr("ID", "Identifiant"), v),
                    _ => continue,
                };
                let button = ToggleButton::new();
                let text = format!("{kind} · {value}");
                let title = label(&text);
                title.set_max_width_chars(26);
                button.set_child(Some(&title));
                button.set_tooltip_text(Some(&text));
                let entry = self.search.clone();
                let text = typed_key(key);
                button.connect_clicked(move |button| {
                    entry.set_text(&text);
                    button.set_active(true);
                });
                self.choices.append(&button);
                button.parent().unwrap().set_focusable(false);
            }
            let all = Button::with_label(self.lang.tr("All settings", "Tous les réglages"));
            all.add_css_class("flat");
            let entry = self.search.clone();
            all.connect_clicked(move |_| {
                entry.set_text("");
                entry.grab_focus();
            });
            self.choices.append(&all);
            all.parent().unwrap().set_focusable(false);
        }
        let reset = was_exact && !next.as_ref().is_some_and(|o| o.exact(&query).is_some());
        self.origin.replace(next);
        if reset {
            self.search.set_text("");
        }
        self.filter();
    }

    fn filter(&self) {
        let lang = self.lang;
        let query = self.search.text();
        let origin = self.origin.borrow();
        let exact = origin.as_ref().and_then(|o| o.exact(&query));
        let text = normalized(&query);
        let rows = self.rows.borrow();
        let mut n = 0;
        for row in rows.iter() {
            let show = matches_query(&row.profile.key, &row.searchable, exact, &text);
            row.card.set_visible(show);
            n += usize::from(show);
        }
        self.search.set_visible(!rows.is_empty());
        self.count.set_visible(!rows.is_empty());
        self.note.set_visible(n > 0);
        self.list.set_visible(n > 0);
        let count = match n {
            0 => lang
                .tr(
                    "No visible settings match this search.",
                    "Aucun réglage visible pour cette recherche.",
                )
                .into(),
            1 => lang.tr("1 visible setting", "1 réglage visible").into(),
            _ => format!("{n} {}", lang.tr("visible settings", "réglages visibles")),
        };
        self.count.set_text(&count);
        if let Some(origin) = origin.as_ref() {
            self.choices
                .set_visible(!rows.is_empty() && !origin.keys.is_empty());
            self.reason
                .set_text(origin.explanation(lang, exact, !rows.is_empty(), n > 0));
            for (index, key) in origin.keys.iter().enumerate() {
                if let Some(button) = self
                    .choices
                    .child_at_index(index as i32)
                    .and_then(|item| item.child())
                    .and_downcast::<ToggleButton>()
                {
                    button.set_active(Some(key) == exact);
                }
            }
        }
    }
}

fn normalized(text: &str) -> String {
    glib::normalize(text.trim().to_lowercase(), glib::NormalizeMode::Default)
        .chars()
        .filter(|c| !c.is_mark())
        .collect()
}

fn matches_query(
    key: &ProfileKey,
    searchable: &str,
    exact: Option<&ProfileKey>,
    text: &str,
) -> bool {
    match exact {
        Some(wanted) => key == wanted,
        None => searchable.contains(text),
    }
}

fn label(text: &str) -> Label {
    Label::builder()
        .label(text)
        .xalign(0.)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .build()
}

fn inset_box(orientation: Orientation) -> Box {
    let body = Box::new(orientation, 6);
    body.set_margin_top(10);
    body.set_margin_bottom(10);
    body.set_margin_start(14);
    body.set_margin_end(14);
    body
}

fn attribution(
    lang: Lang,
    profile: &SavedProfile,
    owner: Option<IdentityId>,
    apps: &[App],
) -> String {
    if profile.scope == Some(ProfileScope::Shared) || profile.key == ProfileKey::SharedNotification
    {
        lang.tr("Shared · Sender unknown", "Partagé · Origine inconnue")
            .into()
    } else if let Some(id) = owner {
        let linked = lang.tr("Linked", "Associé");
        match apps
            .iter()
            .find(|app| app.members.iter().any(|m| m.identity.id == id))
        {
            Some(app) if !app.label.trim().is_empty() => {
                format!("{linked} · {}", app.label.replace('\0', "�"))
            }
            _ => linked.to_owned(),
        }
    } else {
        lang.tr("Unattributed", "Non attribué").into()
    }
}

fn description(lang: Lang, key: &ProfileKey) -> (&str, &'static str) {
    match key {
        ProfileKey::AppName(s) => (
            s,
            lang.tr(
                "Another application can have the same name.",
                "Une autre application peut porter le même nom.",
            ),
        ),
        ProfileKey::AppId(s) => (
            s,
            lang.tr(
                "An application ID alone does not prove which playback used this setting.",
                "L’identifiant seul ne permet pas de savoir si une lecture a utilisé ce réglage.",
            ),
        ),
        ProfileKey::SharedNotification => (
            lang.tr("Notifications", "Notifications"),
            lang.tr(
                "Several applications can send these sounds.",
                "Plusieurs applications peuvent envoyer ces sons.",
            ),
        ),
        ProfileKey::MediaRole(s) => (
            s,
            lang.tr(
                "A role describes a use, such as music. It does not identify the application.",
                "Le rôle décrit un usage, comme la musique. Il ne désigne pas une application.",
            ),
        ),
        ProfileKey::MediaName(s) => (
            s,
            lang.tr(
                "A media name alone cannot identify its source.",
                "Un nom de média seul ne permet pas d’identifier sa source.",
            ),
        ),
        ProfileKey::NodeName(s) => (
            s,
            lang.tr(
                "The audio node name does not identify the application.",
                "Le nom du nœud audio ne permet pas de reconnaître l’application.",
            ),
        ),
    }
}

fn values(lang: Lang, profile: &SavedProfile) -> [String; 3] {
    let mute = match profile.mute {
        Some(true) => lang.tr("On", "Activée"),
        Some(false) => lang.tr("Off", "Désactivée"),
        None => lang.tr("Unknown", "Inconnue"),
    };
    let levels = match &profile.channels {
        Some(levels) => levels
            .iter()
            .map(|&v| lang.exact_level(v))
            .collect::<Vec<_>>()
            .join(" · "),
        None => lang.tr("Unknown", "Inconnus").into(),
    };
    [lang.exact_factor(profile.gain), mute.into(), levels]
}

struct Row {
    profile: SavedProfile,
    source: String,
    searchable: String,
    card: Box,
    body: Box,
}

impl Row {
    fn new(lang: Lang, profile: &SavedProfile, source: String) -> Self {
        let card = Box::new(Orientation::Vertical, 0);
        card.add_css_class("card");
        let body = inset_box(Orientation::Horizontal);
        body.set_spacing(12);
        card.append(&body);
        let info = Box::new(Orientation::Vertical, 3);
        let (name, why) = description(lang, &profile.key);
        let key = typed_key(&profile.key);
        let header = Box::new(Orientation::Horizontal, 8);
        let title = label(name);
        title.set_hexpand(true);
        title.add_css_class("heading");
        title.set_selectable(true);
        header.append(&title);
        let link = label(&source);
        link.add_css_class("caption-heading");
        link.set_selectable(true);
        header.append(&link);
        info.append(&header);
        let technical = label(&key);
        technical.add_css_class("monospace");
        technical.add_css_class("caption");
        technical.add_css_class("dim-label");
        technical.set_selectable(true);
        info.append(&technical);
        let hint = label(why);
        hint.add_css_class("caption");
        info.append(&hint);
        body.append(&info);

        let fields = Box::new(Orientation::Horizontal, 6);
        fields.set_homogeneous(true);
        let headings = [
            lang.tr("Gain", "Gain"),
            lang.tr("Mute", "Sourdine"),
            lang.tr("Levels", "Niveaux"),
        ];
        for (i, (heading, value)) in headings.into_iter().zip(values(lang, profile)).enumerate() {
            let cell = Box::new(Orientation::Horizontal, 6);
            if i != 0 {
                cell.append(&Separator::new(Orientation::Vertical));
            }
            let column = Box::new(Orientation::Vertical, 4);
            column.set_hexpand(true);
            let caption = label(heading);
            caption.add_css_class("caption");

            column.append(&caption);
            let field = label(&value);
            field.set_selectable(true);
            if i == 0 && profile.gain.is_some() {
                field.add_css_class("heading");
            }
            column.append(&field);
            cell.append(&column);
            fields.append(&cell);
        }
        fields.set_valign(gtk4::Align::Center);
        body.append(&fields);
        Self {
            profile: profile.clone(),
            searchable: normalized(&format!("{name} {key} {source} {why}")),
            source,
            card,
            body,
        }
    }

    fn layout(&self, narrow: bool) {
        self.body.set_orientation(if narrow {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        });
        self.body.set_homogeneous(!narrow);
    }
}
