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
    Adjustment, Align, Box, Button, FlowBox, Grid, GridLayoutChild, Image, Label, Orientation,
    ScrolledWindow, SearchEntry, SelectionMode, Separator, ToggleButton,
    accessible::Property,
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
    scan: Box,
    scan_icon: Image,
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
    all: Button,
    reason: Label,
    choices: FlowBox,
    count: Label,
    columns: Grid,
    list: Box,
    note: Box,
    narrow: Cell<bool>,
    light: Cell<bool>,
    origin: RefCell<Option<Origin>>,
    rows: RefCell<Vec<Row>>,
}

fn style(root: &Box) {
    root.add_css_class("vs-profiles");
    let css = gtk4::CssProvider::new();
    css.load_from_data(
        r#"
        .vs-profiles .vs-secondary { font-size: 0.94em; }
        .vs-profiles .vs-profile-name { font-size: 1.12em; font-weight: 700; }
        .vs-profiles .vs-profile-key { font-family: monospace; font-size: 0.88em; }
        .vs-profiles .vs-value { font-weight: 650; font-feature-settings: "tnum"; }
        .vs-profiles .vs-factor { font-size: 1.16em; }
        .vs-profiles .vs-unknown { font-size: 0.95em; font-style: italic; }
        .vs-profiles .vs-scan.vs-amber { padding: 9px 12px; border-radius: 10px; }
        .vs-profiles .vs-criteria flowboxchild { padding: 0; }
        .vs-profiles .vs-criteria button { padding: 4px 10px; min-height: 24px; font-size: 0.94em; }
        .vs-panel.vs-light .vs-profiles .vs-heading { padding-left: 17px; }
        .vs-panel.vs-light .vs-profiles .vs-heading { font-weight: 750; font-size: 1.62em; letter-spacing: -0.55px; }
        .vs-panel.vs-light .vs-profiles .vs-refresh { margin-right: 12px; color: #212528; border-radius: 4px; padding: 3px 5px; }
        .vs-panel.vs-light .vs-profiles .vs-refresh:not(:hover):not(:active) { background: transparent; }
        .vs-panel.vs-light .vs-profiles .vs-refresh:disabled { color: #545b60; opacity: 1; filter: none; }
        .vs-panel.vs-light .vs-profiles .vs-intro { color: #545b60; padding: 10px 17px 13px; }
        .vs-panel.vs-light .vs-profiles .vs-scan {
            padding: 8px 15px; min-height: 25px; border-radius: 0;
            border-top: 1px solid #c8cbca; border-bottom: 1px solid #c8cbca;
        }
        .vs-panel.vs-light .vs-profiles .vs-scan image { margin-top: 4px; }
        .vs-panel.vs-light .vs-profiles .vs-scan:not(.vs-amber) { background: #e8eae9; color: #545b60; }
        .vs-panel.vs-light .vs-profiles .vs-origin {
            border-radius: 0; border-left: 4px solid #ef510f; background: #f5f6f5;
            box-shadow: none; border-bottom: 1px solid #c8cbca; color: #212528;
        }
        .vs-panel.vs-light .vs-profiles .vs-criteria button { border-radius: 4px; }
        .vs-panel.vs-light .vs-profiles .vs-criteria button:checked { background: #303538; color: white; }
        .vs-panel.vs-light .vs-profiles .vs-columns,
        .vs-panel.vs-light .vs-profiles .vs-record { border-bottom: 1px solid #c8cbca; padding: 0 17px; }
        .vs-panel.vs-light .vs-profiles .vs-columns {
            min-height: 36px; background: #f5f6f5; color: #545b60; font-size: 0.94em; font-weight: 620;
        }
        .vs-panel.vs-light .vs-profiles .vs-record { min-height: 69px; padding: 8px 17px; }
        .vs-panel.vs-light .vs-profiles .vs-record menubutton button { padding: 1px; min-height: 18px; min-width: 18px; color: #545b60; }
        .vs-panel.vs-light .vs-profiles .vs-record .vs-profile-name { font-size: 1.16em; }
        .vs-panel.vs-light .vs-profiles .vs-record .vs-profile-key { font-size: 0.9em; }
        .vs-panel.vs-light .vs-profiles .vs-record .vs-factor { font-family: monospace; font-weight: 650; }
        .vs-panel.vs-light .vs-profiles .vs-record .vs-silent { color: #93282c; font-weight: 650; }
        .vs-panel.vs-light .vs-profiles .vs-hint { padding: 12px 17px 0; }
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-heading { font-size: 1.35em; padding-left: 12px; }
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-refresh { margin-right: 7px; }
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-find { padding: 8px 12px 0; }
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-intro,
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-scan,
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-hint { padding-left: 12px; padding-right: 12px; }
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-record { padding: 13px 12px; }
        .vs-panel.vs-light .vs-profiles .vs-narrow .vs-link { color: #545b60; font-size: 0.94em; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles .card { background: #27282d; color: #f4f4f6; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles .vs-origin { border-left: 4px solid #94bdff; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles .vs-factor { color: #f4f4f6; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles .vs-scan.vs-accent { color: #b9bdc8; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles .vs-pill.vs-mint { background: #383a42; color: #e5e6eb; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles button.vs-accent:not(.flat) { background: #303238; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles button.vs-accent:hover { background: #3d4048; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles button.vs-accent:disabled,
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles button.vs-accent:disabled label { color: #9fa4b0; filter: none; opacity: 1; }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles .vs-criteria button:checked {
            background: #304563; color: #f4f4f6; box-shadow: inset 0 0 0 1px #94bdff;
        }
        .vs-panel.vs-dark:not(.vs-high-contrast) .vs-profiles button:focus-visible {
            outline: 2px solid #94bdff; outline-offset: -3px;
        }
        .vs-panel.vs-light .vs-profiles button:focus-visible {
            outline: 2px solid #1e599f; outline-offset: -3px;
        }
        .vs-panel.vs-light .vs-profiles .vs-criteria button:checked:focus-visible { outline-color: white; }
        .vs-profiles .vs-all { padding: 4px 8px; min-height: 22px; font-size: 0.94em; }
    "#,
    );
    gtk4::style_context_add_provider_for_display(
        &root.display(),
        &css,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn secondary(text: &str) -> Label {
    let label = label(text);
    label.add_css_class("vs-secondary");
    label.add_css_class("vs-muted");
    label
}

fn limit_paragraph(label: &Label) {
    label.set_max_width_chars(80);
    label.set_halign(Align::Start);
}

impl Profiles {
    pub(super) fn new(lang: Lang, send: SendCommand) -> Self {
        let root = Box::new(Orientation::Vertical, 0);
        style(&root);
        let page = Box::new(Orientation::Vertical, 10);
        let tools = Grid::new();
        page.append(&tools);
        let heading = label(lang.tr("Saved settings", "Réglages mémorisés"));
        heading.add_css_class("title-3");
        heading.add_css_class("vs-heading");
        heading.set_hexpand(true);
        heading.set_wrap_mode(pango::WrapMode::Word);
        let refresh = Button::new();
        let action = Box::new(Orientation::Horizontal, 6);
        action.append(&Image::from_icon_name("view-refresh-symbolic"));
        let refresh_text = label(lang.tr("Refresh", "Actualiser"));
        refresh_text.set_wrap(false);
        action.append(&refresh_text);
        refresh.set_child(Some(&action));
        refresh.add_css_class("vs-accent");
        refresh.add_css_class("vs-refresh");
        refresh.update_property(&[Property::Label(lang.refresh())]);
        refresh.set_tooltip_text(Some(lang.refresh()));
        refresh.set_valign(gtk4::Align::Center);
        refresh.set_halign(Align::End);
        refresh.set_sensitive(false);
        refresh.connect_clicked(move |button| {
            button.set_sensitive(false);
            send(Command::Refresh);
        });
        tools.attach(&heading, 0, 0, 1, 1);
        tools.attach(&refresh, 2, 0, 1, 1);
        let intro = label(lang.tr(
            "Your audio system can reuse saved settings when playback starts. Several applications can share a setting.",
            "Votre système audio peut réutiliser un réglage au début d’une lecture. Plusieurs applications peuvent partager le même réglage.",
        ));
        intro.add_css_class("vs-intro");
        limit_paragraph(&intro);
        tools.attach(&intro, 0, 2, 3, 1);
        let scan = Box::new(Orientation::Horizontal, 8);
        scan.add_css_class("vs-scan");
        let scan_icon = Image::new();
        scan_icon.set_valign(Align::Start);
        let status = label("");
        status.add_css_class("vs-secondary");
        limit_paragraph(&status);
        scan.append(&scan_icon);
        scan.append(&status);
        tools.attach(&scan, 0, 3, 3, 1);

        let context = Box::new(Orientation::Vertical, 0);
        context.add_css_class("card");
        context.add_css_class("vs-origin");
        context.set_visible(false);
        let body = inset_box(Orientation::Vertical);
        let origin = Box::new(Orientation::Horizontal, 6);
        let title = label("");
        title.add_css_class("vs-profile-name");
        title.set_hexpand(true);
        let all = Button::with_label(lang.tr("All settings", "Tous les réglages"));
        if let Some(text) = all.child().and_downcast::<Label>() {
            text.set_wrap(true);
        }
        all.add_css_class("flat");
        all.add_css_class("vs-accent");
        all.add_css_class("vs-all");
        all.set_valign(Align::Center);
        origin.append(&title);
        origin.append(&all);
        let reason = secondary("");
        limit_paragraph(&reason);
        let choices = FlowBox::builder()
            .selection_mode(SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(4)
            .column_spacing(6)
            .row_spacing(6)
            .build();
        choices.add_css_class("vs-criteria");
        choices.set_halign(Align::Start);
        body.append(&origin);
        body.append(&reason);
        body.append(&choices);
        context.append(&body);
        tools.attach(&context, 0, 4, 3, 1);

        let find = Box::new(Orientation::Horizontal, 7);
        let search = SearchEntry::builder()
            .placeholder_text(lang.tr("Name, ID, role or key", "Nom, identifiant, rôle ou clé"))
            .build();
        search.update_property(&[Property::Label(
            lang.tr("Search saved settings", "Rechercher les réglages mémorisés"),
        )]);
        search.set_width_chars(34);
        search.connect_stop_search(|entry| entry.set_text(""));
        let entry = search.clone();
        all.connect_clicked(move |_| {
            entry.set_text("");
            entry.grab_focus();
        });
        find.append(&search);
        let count = secondary("");
        count.set_hexpand(true);
        count.set_xalign(1.);
        find.append(&count);
        find.add_css_class("vs-find");
        find.set_valign(Align::Center);
        tools.attach(&find, 0, 5, 3, 1);
        let columns = column_titles(lang);
        page.append(&columns);
        let list = Box::new(Orientation::Vertical, 10);
        page.append(&list);
        let note = Box::new(Orientation::Horizontal, 9);
        let hint_icon = Image::from_icon_name("help-about-symbolic");
        hint_icon.set_accessible_role(gtk4::AccessibleRole::Presentation);
        hint_icon.set_valign(Align::Start);
        hint_icon.add_css_class("vs-muted");
        note.append(&hint_icon);
        let hint = secondary("");
        limit_paragraph(&hint);
        note.append(&hint);
        let order = lang.tr(
            "Levels follow file order. Channel positions are unknown.",
            "Les niveaux suivent l’ordre du fichier. Les positions des canaux sont inconnues.",
        );
        note.add_css_class("vs-hint");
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
        let breakpoint = |width| {
            let point = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                width,
                adw::LengthUnit::Sp,
            ));
            adaptive.add_breakpoint(point.clone());
            point
        };
        let tablet = breakpoint(799.);
        follow_table_width(&root.settings(), &tablet);
        breakpoint(620.);
        let phone = breakpoint(475.);
        let small = breakpoint(338.);
        super::preserve_focus(&adaptive, &scroll);
        root.append(&adaptive);
        let view = Rc::new(View {
            lang,
            scroll,
            search,
            context,
            title,
            all,
            reason,
            choices,
            count,
            columns,
            list,
            note,
            narrow: Cell::new(false),
            light: Cell::new(false),
            origin: RefCell::default(),
            rows: RefCell::default(),
        });
        let scan_bar = scan.clone();
        let manager = adw::StyleManager::for_display(&root.display());
        let weak = Rc::downgrade(&view);
        let bin = adaptive.downgrade();
        let apply = Rc::new(move |style: &adw::StyleManager| {
            let (Some(view), Some(bin)) = (weak.upgrade(), bin.upgrade()) else {
                return;
            };
            let light = !style.is_dark() && !style.is_high_contrast();
            let at = bin.current_breakpoint();
            let narrow = at.is_some() && (light || at.as_ref() != Some(&tablet));
            let icon = at.as_ref() == Some(&small) || (light && at.as_ref() == Some(&phone));
            refresh_text.set_visible(!icon);
            hint_icon.set_visible(light);
            if light {
                let caveat = lang.tr(
                    "A matching name or ID does not prove the setting was applied.",
                    "Un nom ou un identifiant ne suffit pas à confirmer que le réglage a été appliqué.",
                );
                hint.set_text(&format!("{caveat} {order}"));
            } else {
                hint.set_text(order);
            }
            let margin = if light {
                0
            } else if narrow {
                9
            } else {
                16
            };
            page.set_margin_start(margin);
            page.set_margin_end(margin);
            page.set_spacing(if light { 0 } else { 10 });
            view.list.set_spacing(page.spacing());
            tools.set_row_spacing(page.spacing() as u32);
            tools.set_column_spacing(if light { 14 } else { 8 });
            let inline = light && !narrow;
            let cell = grid_cell(&tools, &find);
            cell.set_column(i32::from(inline));
            cell.set_column_span(if inline { 1 } else { 3 });
            cell.set_row(if inline {
                0
            } else if light {
                1
            } else {
                5
            });
            find.set_orientation(if narrow {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            });
            view.search.set_width_chars(if narrow {
                -1
            } else if light {
                25
            } else {
                34
            });
            view.count
                .set_xalign(if !light && narrow { 0. } else { 1. });
            if view.light.replace(light) != light {
                if light {
                    find.remove(&view.count);
                    scan_bar.append(&view.count);
                } else {
                    scan_bar.remove(&view.count);
                    find.append(&view.count);
                }
            }
            view.narrow.set(narrow);
            if narrow {
                page.add_css_class("vs-narrow");
            } else {
                page.remove_css_class("vs-narrow");
            }
            for row in view.rows.borrow_mut().iter_mut() {
                row.layout(lang, light, narrow);
            }
            view.filter();
        });
        apply(&manager);
        let layout = Rc::downgrade(&apply);
        let changed = move |style: &adw::StyleManager| {
            if let Some(apply) = layout.upgrade() {
                apply(style);
            }
        };
        manager.connect_dark_notify(changed.clone());
        manager.connect_high_contrast_notify(changed);
        adaptive.connect_current_breakpoint_notify(move |_| apply(&manager));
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
            scan,
            scan_icon,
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
        }
        let warning = update.history_failed
            || update.profile_diagnostic.is_some()
            || data.freshness == ProfileStatus::Stale
            || (data.freshness == ProfileStatus::Unknown && !update.scanning);
        let (color, icon) = if warning {
            ("vs-amber", "dialog-warning-symbolic")
        } else if update.scanning {
            ("vs-muted", "view-refresh-symbolic")
        } else {
            ("vs-accent", "object-select-symbolic")
        };
        if !self.scan.has_css_class(color) {
            self.scan.set_css_classes(&["vs-scan", color]);
            self.scan_icon.set_icon_name(Some(icon));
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
            let mut row = Row::new(view.lang, profile, source, owner.is_some());
            row.layout(view.lang, view.light.get(), view.narrow.get());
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
                title.set_max_width_chars(36);
                title.set_xalign(0.5);
                button.set_child(Some(&title));
                button.update_property(&[Property::Label(&text)]);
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
        self.columns
            .set_visible(n > 0 && self.light.get() && !self.narrow.get());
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
            let selectable = !rows.is_empty() && !origin.keys.is_empty();
            self.choices.set_visible(selectable);
            self.all.set_visible(selectable);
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
    // Keys and application names can also appear in titles and search criteria.
    // Allow character breaks without displaying a hyphen absent from the value.
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrInt::new_insert_hyphens(false));
    Label::builder()
        .label(text)
        .attributes(&attributes)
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

fn shared(profile: &SavedProfile) -> bool {
    profile.scope == Some(ProfileScope::Shared) || profile.key == ProfileKey::SharedNotification
}

fn attribution(
    lang: Lang,
    profile: &SavedProfile,
    owner: Option<IdentityId>,
    apps: &[App],
) -> String {
    if shared(profile) {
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
    linked: bool,
    selectable: Vec<Label>,
    layout: Option<Layout>,
}

enum Layout {
    Cards {
        body: Box,
        divider: Separator,
        cells: Vec<Box>,
    },
    Table {
        grid: Grid,
        captions: Vec<Label>,
        speaker: Image,
    },
}

impl Row {
    fn new(lang: Lang, profile: &SavedProfile, source: String, linked: bool) -> Self {
        let card = Box::new(Orientation::Vertical, 0);
        let (name, why) = description(lang, &profile.key);
        let key = typed_key(&profile.key);
        Self {
            profile: profile.clone(),
            searchable: normalized(&format!("{name} {key} {source} {why}")),
            source,
            card,
            linked,
            selectable: Vec::new(),
            layout: None,
        }
    }

    fn layout(&mut self, lang: Lang, light: bool, narrow: bool) {
        // Only a theme switch changes the widget tree. Keep selectable text
        // and keyboard focus intact as the window crosses a breakpoint.
        if self.layout.is_none() || light != matches!(self.layout, Some(Layout::Table { .. })) {
            self.rebuild(lang, light);
        }
        match self.layout.as_ref().unwrap() {
            Layout::Cards {
                body,
                divider,
                cells,
            } => {
                for cell in cells {
                    cell.set_spacing(if narrow { 4 } else { 9 });
                }
                divider.set_visible(!narrow);
                body.set_spacing(if narrow { 10 } else { 14 });
                body.set_orientation(if narrow {
                    Orientation::Vertical
                } else {
                    Orientation::Horizontal
                });
                body.set_homogeneous(!narrow);
            }
            Layout::Table {
                grid,
                captions,
                speaker,
            } => {
                grid.set_row_spacing(if narrow { 8 } else { 0 });
                let cells = std::iter::successors(grid.first_child(), WidgetExt::next_sibling);
                for (cell, (column, row, span)) in cells.zip(positions(narrow)) {
                    let layout = grid_cell(grid, &cell);
                    layout.set_column(column);
                    layout.set_row(row);
                    layout.set_column_span(span);
                    cell.set_margin_end(if narrow { 0 } else { 12 });
                }
                for caption in captions {
                    caption.set_visible(narrow);
                }
                speaker.set_visible(!narrow && self.profile.mute.is_some());
            }
        }
    }

    fn rebuild(&mut self, lang: Lang, light: bool) {
        // Detaching a label clears its selection, even if another control has focus.
        let saved = self
            .selectable
            .iter()
            .map(|label| (label.is_focus(), label.selection_bounds()))
            .collect::<Vec<_>>();
        if let Some(child) = self.card.first_child() {
            if self
                .card
                .state_flags()
                .contains(gtk4::StateFlags::FOCUS_WITHIN)
                && let Some(root) = self.card.root()
            {
                root.set_focus(None::<&gtk4::Widget>);
            }
            self.card.remove(&child);
        }
        self.selectable.clear();
        self.layout = Some(self.build(lang, light));
        for (label, (focused, bounds)) in self.selectable.iter().zip(saved) {
            if focused && let Some(root) = label.root() {
                root.set_focus(Some(label));
            }
            // Let GTK release the previous label's primary selection first.
            if let Some((start, end)) = bounds {
                let label = label.clone();
                glib::idle_add_local_once(move || {
                    if label.is_mapped() {
                        label.select_region(start, end);
                    }
                });
            }
        }
    }

    fn build(&mut self, lang: Lang, light: bool) -> Layout {
        // Both layouts construct the same selectable fields in this order.
        let mut selectable = |text: &str| {
            let widget = label(text);
            widget.set_selectable(true);
            self.selectable.push(widget.clone());
            widget
        };
        let profile = &self.profile;
        let (name, why) = description(lang, &profile.key);
        let title = selectable(name);
        title.add_css_class("vs-profile-name");
        let link = selectable(&self.source);
        link.set_valign(Align::Center);
        let technical = selectable(&typed_key(&profile.key));
        technical.add_css_class("vs-profile-key");
        technical.add_css_class("vs-muted");
        let info = Box::new(Orientation::Vertical, 3);
        info.set_valign(Align::Center);
        let headings = [
            lang.tr("Gain", "Gain"),
            lang.tr("Mute", "Sourdine"),
            lang.tr("Levels", "Niveaux"),
        ];
        let fields = headings
            .into_iter()
            .zip(values(lang, profile))
            .map(|(heading, value)| {
                let field = selectable(&value);
                field.update_property(&[Property::Label(&format!("{heading} · {value}"))]);
                (secondary(heading), field)
            });
        if light {
            self.card.remove_css_class("card");
            let grid = Grid::builder()
                .column_homogeneous(true)
                .vexpand(false)
                .build();
            grid.add_css_class("vs-record");
            info.set_vexpand(true);
            info.append(&title);
            info.append(&technical);
            grid.attach(&info, 0, 0, 1, 1);
            link.add_css_class("vs-link");
            link.set_hexpand(true);
            link.update_property(&[Property::Description(why)]);
            let attribution = Box::new(Orientation::Horizontal, 4);
            attribution.append(&link);
            attribution.append(&explanation(lang, why));
            grid.attach(&attribution, 1, 0, 1, 1);

            let speaker = Image::from_icon_name(if profile.mute == Some(true) {
                "audio-volume-muted-symbolic"
            } else {
                "audio-volume-high-symbolic"
            });
            speaker.set_accessible_role(gtk4::AccessibleRole::Presentation);
            let mut captions = Vec::new();
            for (i, (caption, field)) in fields.enumerate() {
                let group = Box::new(Orientation::Vertical, 4);
                group.set_valign(Align::Center);
                group.append(&caption);
                captions.push(caption);
                match i {
                    0 => {
                        group.append(&field);
                        if let Some(gain) = profile.gain {
                            field.add_css_class("vs-factor");
                            field.update_property(&[Property::Description(
                                super::scale_description(lang),
                            )]);
                            group.append(&gain_bar(lang, gain));
                        }
                    }
                    1 => {
                        let state = Box::new(Orientation::Horizontal, 4);
                        state.append(&speaker);
                        state.append(&field);
                        if profile.mute == Some(true) {
                            state.add_css_class("vs-silent");
                        }
                        group.append(&state);
                    }
                    _ => group.append(&field),
                }
                grid.attach(&group, i as i32 + 2, 0, 1, 1);
            }
            self.card.append(&grid);
            return Layout::Table {
                grid,
                captions,
                speaker,
            };
        }

        self.card.add_css_class("card");
        let body = inset_box(Orientation::Horizontal);
        body.set_margin_top(12);
        body.set_margin_bottom(12);
        self.card.append(&body);
        let header = Box::new(Orientation::Horizontal, 8);
        header.append(&title);
        link.add_css_class("caption-heading");
        link.add_css_class("vs-pill");
        if shared(profile) {
            link.add_css_class("vs-lilac");
        } else if self.linked {
            link.add_css_class("vs-mint");
        } else {
            link.add_css_class("vs-wash");
            link.add_css_class("vs-muted");
        }
        header.append(&link);
        info.append(&header);
        info.append(&technical);
        let explanation = secondary(why);
        limit_paragraph(&explanation);
        info.append(&explanation);
        body.append(&info);

        let measurements = Box::new(Orientation::Horizontal, 5);
        let known = [
            profile.gain.is_some(),
            profile.mute.is_some(),
            profile.channels.is_some(),
        ];
        let divider = Separator::new(Orientation::Vertical);
        let mut cells = Vec::new();
        for (i, (caption, field)) in fields.enumerate() {
            let cell = Box::new(Orientation::Horizontal, 9);
            if i == 0 {
                cell.append(&divider);
            } else {
                cell.append(&Separator::new(Orientation::Vertical));
            }
            let column = Box::new(Orientation::Vertical, 4);
            column.set_hexpand(true);
            column.append(&caption);
            // Keep the mute state intact. Channel lists can span several lines.
            if i == 1 {
                field.set_wrap_mode(pango::WrapMode::Word);
            }
            if known[i] {
                field.add_css_class("vs-value");
                if i == 0 {
                    field.add_css_class("vs-accent");
                    field.add_css_class("vs-factor");
                }
            } else {
                field.add_css_class("vs-unknown");
                field.add_css_class("vs-muted");
            }
            column.append(&field);
            cell.append(&column);
            measurements.append(&cell);
            cells.push(cell);
        }
        measurements.set_valign(Align::Center);
        body.append(&measurements);
        Layout::Cards {
            body,
            divider,
            cells,
        }
    }
}

fn follow_table_width(settings: &gtk4::Settings, tablet: &adw::Breakpoint) {
    // Sp already follows DPI. An independently enlarged system font
    // also needs more room for the five columns and the tools.
    let width = tablet.downgrade();
    let size_table = move |settings: &gtk4::Settings| {
        if let Some(tablet) = width.upgrade() {
            let points = settings
                .gtk_font_name()
                .map_or(0, |name| pango::FontDescription::from_string(&name).size());
            let scale = f64::from(points) / f64::from(11 * pango::SCALE);
            tablet.set_condition(Some(&adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                799. * scale.max(1.),
                adw::LengthUnit::Sp,
            )));
        }
    };
    size_table(settings);
    settings.connect_gtk_font_name_notify(size_table);
}

fn grid_cell(grid: &Grid, child: &impl IsA<gtk4::Widget>) -> GridLayoutChild {
    grid.layout_manager()
        .unwrap()
        .layout_child(child)
        .downcast()
        .unwrap()
}

// The heading and each row use the same proportions, independently of
// lengthy keys or channel values. Stack identity and attribution on phones.
fn positions(narrow: bool) -> [(i32, i32, i32); 5] {
    if narrow {
        [(0, 0, 31), (0, 1, 31), (0, 2, 9), (9, 2, 12), (21, 2, 10)]
    } else {
        [(0, 0, 15), (15, 0, 11), (26, 0, 9), (35, 0, 8), (43, 0, 6)]
    }
}

fn column_titles(lang: Lang) -> Grid {
    let grid = Grid::builder()
        .column_homogeneous(true)
        .vexpand(false)
        .build();
    grid.add_css_class("vs-columns");
    for (text, (column, row, span)) in [
        lang.tr("Name and criterion", "Nom et critère"),
        lang.tr("Attribution", "Attribution"),
        lang.tr("Saved gain", "Gain mémorisé"),
        lang.tr("Mute", "Sourdine"),
        lang.tr("Levels", "Niveaux"),
    ]
    .into_iter()
    .zip(positions(false))
    {
        let heading = label(text);
        heading.set_vexpand(true);
        grid.attach(&heading, column, row, span, 1);
    }
    grid
}

fn explanation(lang: Lang, why: &str) -> gtk4::MenuButton {
    let text = label(why);
    text.set_max_width_chars(30);
    let help = gtk4::MenuButton::builder()
        .icon_name("help-about-symbolic")
        .has_frame(false)
        .valign(Align::Center)
        .tooltip_text(why)
        .popover(&gtk4::Popover::builder().child(&text).build())
        .build();
    help.update_property(&[Property::Label(
        lang.tr("About attribution", "À propos de l’attribution"),
    )]);
    help
}

fn gain_bar(lang: Lang, gain: f64) -> gtk4::DrawingArea {
    const MAX_GAIN: f64 = 1.5;
    let bar = gtk4::DrawingArea::builder()
        .content_height(14)
        .margin_end(20)
        .accessible_role(gtk4::AccessibleRole::Presentation)
        .tooltip_text(super::scale_description(lang))
        .build();
    bar.set_draw_func(move |_, cr, width, height| {
        let w = f64::from(width);
        let y = f64::from(height / 2);
        cr.set_source_rgb(210. / 255., 214. / 255., 213. / 255.);
        cr.rectangle(0., y - 3., w, 6.);
        let _ = cr.fill();
        cr.set_source_rgb(81. / 255., 88. / 255., 90. / 255.);
        cr.rectangle(0., y - 3., (w * gain / MAX_GAIN).min(w), 6.);
        let _ = cr.fill();
        cr.set_source_rgb(42. / 255., 48. / 255., 50. / 255.);
        cr.rectangle((w / MAX_GAIN).round(), y - 7., 2., 14.);
        if gain > MAX_GAIN {
            cr.move_to(w - 5., y - 7.);
            cr.line_to(w, y);
            cr.line_to(w - 5., y + 7.);
        }
        let _ = cr.fill();
    });
    bar
}
