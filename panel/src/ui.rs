//! Keep each page and its controls alive across data updates and navigation.
mod cards;
mod history;
mod profiles;

use crate::{
    backend::{Command, ConnectionStatus, StartError, Update},
    i18n::Lang,
    model::Filter,
};
use cards::Cards;
use gtk4::{self as gtk, Label, Orientation, prelude::*};
use history::History;
use libadwaita as adw;
use profiles::Profiles;
use std::{cell::Cell, rc::Rc};
use volume_scout_core::ApplicationId;
use volume_scout_native::ProfileDiagnostic;

type SendCommand = Rc<dyn Fn(Command)>;

enum HistoryAction {
    Open(ApplicationId, String),
    Clear,
}

type HistoryRequest = Rc<Cell<Option<HistoryAction>>>;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SaveState {
    #[default]
    Idle,
    Pending,
    CloseAfterSave,
    SavedAndClosing,
}

#[derive(Default, Clone)]
pub struct Save(Rc<Cell<SaveState>>);

impl Save {
    fn pending(&self) -> bool {
        self.0.get() != SaveState::Idle
    }

    fn start(&self) -> bool {
        if self.pending() {
            return false;
        }
        self.0.set(SaveState::Pending);
        true
    }

    pub fn allow_close(&self) -> bool {
        match self.0.get() {
            SaveState::Idle | SaveState::SavedAndClosing => true,
            _ => {
                self.0.set(SaveState::CloseAfterSave);
                false
            }
        }
    }

    fn finish(&self, success: bool) {
        self.0
            .set(if success && self.0.get() == SaveState::CloseAfterSave {
                SaveState::SavedAndClosing
            } else {
                SaveState::Idle
            });
    }

    pub fn should_close(&self) -> bool {
        self.0.get() == SaveState::SavedAndClosing
    }
}

fn label() -> Label {
    Label::builder()
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}

fn inset(content: &gtk::Box) {
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_top(12);
    content.set_margin_bottom(16);
}

fn clamp(content: &gtk::Box) -> adw::Clamp {
    adw::Clamp::builder()
        .maximum_size(760)
        .tightening_threshold(640)
        .child(content)
        .build()
}

fn scroll(content: &gtk::Box) -> gtk::ScrolledWindow {
    inset(content);
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp(content))
        .build()
}

struct Home {
    root: gtk::Box,
    all: gtk::ToggleButton,
    search: gtk::SearchEntry,
    cards: Cards,
    scroll: gtk::ScrolledWindow,
    main_position: gtk::Adjustment,
    all_position: gtk::Adjustment,
}

impl Home {
    fn new(
        lang: Lang,
        send: SendCommand,
        save: Save,
        changed: &Rc<Cell<bool>>,
        history: HistoryRequest,
    ) -> Self {
        let root = gtk::Box::new(Orientation::Vertical, 0);
        let inputs = gtk::Box::new(Orientation::Vertical, 10);
        inset(&inputs);
        inputs.set_margin_bottom(0);
        let filters = gtk::Box::new(Orientation::Horizontal, 0);
        filters.add_css_class("linked");
        filters.set_homogeneous(true);
        let main =
            gtk::ToggleButton::with_label(lang.tr("Favorites & active", "Favoris et actives"));
        main.set_active(true);
        let all = gtk::ToggleButton::builder()
            .label(lang.tr("All", "Toutes"))
            .tooltip_text(lang.tr("All applications", "Toutes les applications"))
            .group(&main)
            .build();
        filters.append(&main);
        filters.append(&all);
        let search = gtk::SearchEntry::builder()
            .placeholder_text(lang.tr("Search applications", "Rechercher une application"))
            .visible(false)
            .build();
        inputs.append(&filters);
        inputs.append(&search);
        root.append(&clamp(&inputs));
        let open = Rc::new(move |id, name| history.set(Some(HistoryAction::Open(id, name))));
        let cards = Cards::new(lang, send, save, Some(open));
        let scroll = scroll(&cards.root);
        let main_position = scroll.vadjustment();
        let all_position = gtk::Adjustment::default();
        root.append(&scroll);

        let redraw = changed.clone();
        all.connect_toggled(move |_| redraw.set(true));
        let redraw = changed.clone();
        let position = all_position.clone();
        search.connect_changed(move |_| {
            position.set_value(0.);
            redraw.set(true);
        });
        search.connect_stop_search(|entry| entry.set_text(""));
        Self {
            root,
            all,
            search,
            cards,
            scroll,
            main_position,
            all_position,
        }
    }

    fn update(&mut self, update: &Update) {
        // A single set of cards keeps the same expanded rows. Each filter
        // has its own scroll position. The query applies only to All.
        let text = self.search.text();
        let (filter, query, position) = if self.all.is_active() {
            (Filter::All, text.trim(), &self.all_position)
        } else {
            (Filter::Main, "", &self.main_position)
        };
        if self.scroll.vadjustment() != *position {
            self.scroll.set_vadjustment(Some(position));
            self.search.set_visible(self.all.is_active());
        }
        self.cards.update(update, filter, query);
    }
}

struct Protection {
    root: gtk::ScrolledWindow,
    caption: Label,
    cards: Cards,
}

impl Protection {
    fn new(lang: Lang, send: SendCommand, save: Save) -> Self {
        let content = gtk::Box::new(Orientation::Vertical, 12);
        let heading = gtk::Box::new(Orientation::Vertical, 4);
        let title = label();
        title.add_css_class("title-3");
        title.set_text(lang.tr("Protection is inactive", "Protection inactive"));
        let caption = label();
        caption.add_css_class("dim-label");
        heading.append(&title);
        heading.append(&caption);
        content.append(&heading);
        let cards = Cards::new(lang, send, save, None);
        content.append(&cards.root);
        Self {
            root: scroll(&content),
            caption,
            cards,
        }
    }

    fn update(&mut self, lang: Lang, update: &Update) {
        let message = if !update.startup_errors.is_empty() {
            lang.tr(
                "Saved preferences are unavailable.",
                "Les préférences enregistrées sont indisponibles.",
            )
        } else if update.snapshot.suspended {
            lang.tr("Global suspension requested. Volume Scout keeps these preferences without applying them.",
                "Suspension globale demandée. Volume Scout conserve ces préférences sans les appliquer.")
        } else {
            lang.tr("These are saved preferences. Volume Scout makes no automatic adjustments.",
                "Voici les préférences enregistrées. Volume Scout n’applique aucune correction automatique.")
        };
        self.caption.set_text(message);
        self.cards.update(update, Filter::Protection, "");
    }
}

// Keep diagnostics readable and selectable, without letting a long list of
// configuration errors push the controls or navigation out of the window.
struct Notices {
    root: gtk::ScrolledWindow,
    errors: Label,
    profile: Label,
}

impl Notices {
    fn new() -> Self {
        let content = gtk::Box::new(Orientation::Vertical, 6);
        inset(&content);
        content.set_margin_bottom(4);
        let errors = label();
        errors.set_selectable(true);
        errors.add_css_class("error");
        let profile = label();
        profile.set_selectable(true);
        content.append(&errors);
        content.append(&profile);
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .max_content_height(108)
            .propagate_natural_height(true)
            .child(&content)
            .visible(false)
            .build();
        Self {
            root,
            errors,
            profile,
        }
    }

    fn show(&self, errors: &str, profile: &str, blocking: bool) {
        let errors = errors.replace('\0', "�");
        if self.errors.text() != errors || self.profile.text() != profile {
            self.errors.set_text(&errors);
            self.errors.set_visible(!errors.is_empty());
            self.profile.set_text(profile);
            self.profile.set_visible(!profile.is_empty());
            self.root
                .set_visible(!errors.is_empty() || !profile.is_empty());
            self.root.vadjustment().set_value(0.);
        }
        if blocking {
            self.profile.add_css_class("error");
        } else {
            self.profile.remove_css_class("error");
        }
    }
}

pub struct Panel {
    pub root: adw::ToolbarView,
    pub save: Save,
    lang: Lang,
    demo: bool,
    title: adw::WindowTitle,
    notices: Notices,
    pages: adw::ViewStack,
    home: Home,
    protection: Protection,
    profiles: Profiles,
    history: History,
    history_request: HistoryRequest,
    back: gtk::Button,
    changed: Rc<Cell<bool>>,
    current: Option<Update>,
}

impl Panel {
    pub fn new(lang: Lang, send: SendCommand) -> Self {
        let root = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let title = adw::WindowTitle::new("Volume Scout", lang.loading());
        // Respect the host window's title, including a demo designation.
        title.connect_root_notify(|title| {
            if let Some(window) = title.root().and_downcast::<gtk::Window>()
                && let Some(name) = window.title()
            {
                title.set_title(&name);
            }
        });
        header.set_title_widget(Some(&title));
        root.add_top_bar(&header);

        let changed = Rc::new(Cell::new(true));
        let save = Save::default();
        let history_request = HistoryRequest::default();
        let home = Home::new(
            lang,
            send.clone(),
            save.clone(),
            &changed,
            history_request.clone(),
        );
        let protection = Protection::new(lang, send.clone(), save.clone());
        let profiles = Profiles::new(lang, send);
        let history = History::new(lang);
        let pages = adw::ViewStack::builder()
            .vexpand(true)
            .vhomogeneous(false)
            .hhomogeneous(false)
            .build();
        pages.add_titled_with_icon(
            &home.root,
            Some("home"),
            lang.tr("Home", "Accueil"),
            "go-home-symbolic",
        );
        pages.add_titled_with_icon(
            &protection.root,
            Some("protection"),
            "Protection",
            "security-high-symbolic",
        );
        pages.add_titled_with_icon(
            &profiles.root,
            Some("profiles"),
            lang.tr("Profiles", "Profils"),
            "folder-symbolic",
        );
        pages.add_titled_with_icon(
            &history.root,
            Some("history"),
            lang.tr("History", "Historique"),
            "document-open-recent-symbolic",
        );
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text(lang.tr("Back to Home", "Retour à l’accueil"))
            .visible(false)
            .build();
        let weak_pages = pages.downgrade();
        back.connect_clicked(move |_| {
            if let Some(pages) = weak_pages.upgrade() {
                pages.set_visible_child_name("home");
            }
        });
        header.pack_start(&back);

        let redraw = changed.clone();
        let request = history_request.clone();
        pages.connect_visible_child_notify(move |stack| {
            if stack.visible_child_name().as_deref() != Some("history") {
                request.set(Some(HistoryAction::Clear));
            }
            redraw.set(true);
        });
        let navigation = adw::ViewSwitcherBar::builder()
            .stack(&pages)
            .reveal(true)
            .build();
        root.add_bottom_bar(&navigation);
        let notices = Notices::new();
        let content = gtk::Box::new(Orientation::Vertical, 0);
        content.append(&notices.root);
        content.append(&pages);
        root.set_content(Some(&content));
        Self {
            root,
            save,
            lang,
            title,
            demo: false,
            notices,
            pages,
            home,
            protection,
            profiles,
            history,
            history_request,
            back,
            changed,
            current: None,
        }
    }

    pub fn set_demo(&mut self) {
        self.demo = true;
        self.changed.set(true);
    }

    pub fn failed(&self, error: StartError) {
        self.title.set_subtitle("");
        self.notices.show(self.lang.startup(error), "", false);
        self.pages.set_sensitive(false);
    }

    pub fn tick(&mut self, incoming: Option<Update>) {
        if let Some(frame) = incoming {
            if self
                .current
                .as_ref()
                .is_some_and(|old| old.saves != frame.saves)
            {
                self.save.finish(frame.save_error.is_none());
                if frame.save_error.is_some() {
                    self.notices.root.vadjustment().set_value(0.);
                }
            }
            self.current = Some(frame);
            self.changed.set(true);
        }
        if self.save.pending()
            && !self.save.should_close()
            && self.title.subtitle() != self.lang.saving()
        {
            self.title.set_subtitle(self.lang.saving());
        }
        // Card callbacks never borrow the panel or retain the widget tree.
        // Resolve the selected app by its catalog ID even for duplicate labels.
        match self.history_request.take() {
            Some(HistoryAction::Open(id, name)) => {
                self.history.show_app(id, &name);
                self.back.set_visible(true);
                self.pages.set_visible_child_name("history");
            }
            Some(HistoryAction::Clear) if self.back.get_visible() => {
                self.history.clear_app();
                self.back.set_visible(false);
            }
            _ => {}
        }
        if !self.changed.replace(false) {
            return;
        }
        let Some(update) = &self.current else { return };
        let lang = self.lang;
        if !self.save.pending() {
            let status = match update.status {
                ConnectionStatus::Ready if self.demo => {
                    lang.tr("Simulated playbacks", "Lectures simulées")
                }
                _ if self.demo => lang.tr("Simulated disconnection", "Déconnexion simulée"),
                ConnectionStatus::MissingSocket | ConnectionStatus::Offline => lang.tr(
                    "Offline · Activity unknown",
                    "Hors ligne · Activité inconnue",
                ),
                ConnectionStatus::Discovering => {
                    lang.tr("Finding playbacks…", "Recherche de lectures…")
                }
                ConnectionStatus::Ready => lang.status(update.status),
            };
            self.title.set_subtitle(status);
            self.title
                .set_tooltip_text((!self.demo).then(|| lang.status(update.status)));
        }
        let profile = update
            .profile_diagnostic
            .map(|d| lang.profile_message(d))
            .unwrap_or_default();
        let blocking = !matches!(update.profile_diagnostic, Some(ProfileDiagnostic::Line(_, problem)) if problem.is_warning());
        self.notices
            .show(&lang.warnings(update), &profile, blocking);
        match self.pages.visible_child_name().as_deref() {
            Some("home") => self.home.update(update),
            Some("protection") => self.protection.update(lang, update),
            Some("profiles") => self.profiles.update(update),
            Some("history") => self.history.update(update),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Save;

    #[test]
    fn close_waits_for_save_and_stays_open_on_failure() {
        let save = Save::default();
        assert!(save.start());
        assert!(!save.allow_close());
        assert!(!save.start());
        save.finish(false);
        assert!(!save.should_close());
        assert!(save.allow_close());
        assert!(save.start());
        assert!(!save.allow_close());
        save.finish(true);
        assert!(save.should_close());
        assert!(save.allow_close());
    }
}
