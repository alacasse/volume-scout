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
use gtk4::{self as gtk, Label, Orientation, gdk, glib, prelude::*};
use history::History;
use libadwaita::{self as adw, prelude::BreakpointBinExt};
use profiles::Profiles;
use std::{cell::Cell, rc::Rc};
use volume_scout_core::{ApplicationId, PlaybackId};
use volume_scout_native::ProfileDiagnostic;

type SendCommand = Rc<dyn Fn(Command)>;

enum Destination {
    Journal(ApplicationId, String, Option<PlaybackId>),
    Settings(Option<ApplicationId>, Option<PlaybackId>),
}

type Navigate = Rc<dyn Fn(Destination)>;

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
        .maximum_size(1080)
        .tightening_threshold(860)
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

fn scale_help(lang: Lang) -> gtk::MenuButton {
    let scale = label();
    scale.set_max_width_chars(32);
    scale.set_text(lang.tr(
        "Gain gauges run from 0 to 1.5× with a mark at 1×. The mixing ceiling is separate.",
        "Gain de 0 à 1,5× sur toutes les jauges, avec un repère à 1×. Le plafond de mixage est distinct.",
    ));
    let title = lang.tr("Reading gain gauges", "Lire les jauges de gain");
    let popover = gtk::Popover::builder().child(&scale).build();
    let help = gtk::MenuButton::builder()
        .icon_name("help-about-symbolic")
        .has_frame(false)
        .tooltip_text(title)
        .popover(&popover)
        .valign(gtk::Align::Center)
        .build();
    help.update_property(&[gtk::accessible::Property::Label(title)]);
    help
}

struct Home {
    root: adw::BreakpointBin,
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
        navigate: Navigate,
    ) -> Self {
        let page = gtk::Box::new(Orientation::Vertical, 6);
        let root = adw::BreakpointBin::builder()
            .child(&page)
            .vexpand(true)
            .width_request(280)
            .height_request(180)
            .build();
        let inputs = gtk::Grid::builder()
            .column_spacing(8)
            .row_spacing(6)
            .margin_top(6)
            .build();
        let heading = gtk::Box::new(Orientation::Horizontal, 4);
        let title = Label::new(Some("Applications"));
        title.add_css_class("heading");
        heading.append(&title);
        heading.append(&scale_help(lang));
        let filters = gtk::Box::new(Orientation::Horizontal, 0);
        filters.add_css_class("linked");
        filters.set_halign(gtk::Align::End);
        filters.set_hexpand(true);
        let main =
            gtk::ToggleButton::with_label(lang.tr("Favorites & active", "Favoris et actives"));
        if let Some(text) = main.child().and_downcast::<Label>() {
            text.set_wrap(true);
            text.set_justify(gtk::Justification::Center);
        }
        main.set_active(true);
        let all = gtk::ToggleButton::builder()
            .label(lang.tr("All", "Toutes"))
            .tooltip_text(lang.tr("All applications", "Toutes les applications"))
            .group(&main)
            .build();
        filters.append(&main);
        filters.append(&all);
        let search = gtk::SearchEntry::builder()
            .placeholder_text(lang.tr(
                "Application, identity or playback #11",
                "Application, identité ou flux #11",
            ))
            .visible(false)
            .build();
        search.set_hexpand(true);
        inputs.attach(&heading, 0, 0, 1, 1);
        inputs.attach(&search, 1, 0, 1, 1);
        inputs.attach(&filters, 2, 0, 1, 1);
        page.append(&inputs);

        // Reflow the same entry without reparenting it or losing focus.
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            680.,
            adw::LengthUnit::Sp,
        ));
        let layout = inputs.layout_manager().unwrap();
        let cell = layout.layout_child(&search);
        narrow.add_setter(&cell, "row", Some(&1.to_value()));
        narrow.add_setter(&cell, "column", Some(&0.to_value()));
        narrow.add_setter(&cell, "column-span", Some(&2.to_value()));
        narrow.add_setter(
            &layout.layout_child(&filters),
            "column",
            Some(&1.to_value()),
        );
        let cards = Cards::new(lang, send, save, navigate);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vexpand(true)
            .child(&cards.root)
            .build();
        cards.root.set_margin_bottom(12);
        for widget in [inputs.upcast_ref::<gtk::Widget>(), cards.root.upcast_ref()] {
            widget.set_margin_start(12);
            widget.set_margin_end(12);
            narrow.add_setter(widget, "margin-start", Some(&6.to_value()));
            narrow.add_setter(widget, "margin-end", Some(&6.to_value()));
        }
        root.add_breakpoint(narrow);
        // Adwaita temporarily unmaps the page when changing breakpoints.
        // Restore the entry's focus without selecting the existing query.
        let editing = Rc::new(glib::WeakRef::<gtk::Text>::new());
        let pending = editing.clone();
        root.connect_current_breakpoint_notify(move |bin| {
            let text = bin
                .root()
                .and_then(|r| r.focus())
                .and_downcast::<gtk::Text>()
                .filter(|text| text.is_ancestor(bin));
            pending.set(text.as_ref());
        });
        page.connect_map(move |_| {
            if let Some(text) = editing.upgrade() {
                editing.set(None);
                glib::idle_add_local_once(move || {
                    if text.is_mapped() {
                        text.grab_focus_without_selecting();
                    }
                });
            }
        });
        let main_position = scroll.vadjustment();
        let all_position = gtk::Adjustment::default();
        page.append(&scroll);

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    History,
    Profiles,
}

enum Request {
    Global(Page),
    Context(Destination),
}

impl Request {
    fn page(&self) -> Page {
        match self {
            Self::Global(page) => *page,
            Self::Context(Destination::Journal(..)) => Page::History,
            Self::Context(Destination::Settings(..)) => Page::Profiles,
        }
    }
}

// A tab can be selected while the worker is still loading its first frame.
// Consume the last request only when the page can actually be rendered.
fn next_frame<'a>(
    current: Option<&'a Update>,
    changed: &Cell<bool>,
    pending: &Cell<Option<Request>>,
) -> Option<(&'a Update, Option<Request>)> {
    let update = current?;
    let request = pending.take();
    (changed.replace(false) || request.is_some()).then_some((update, request))
}

// The active tab can be clicked again to leave a scoped view. Listening
// only for changes of the visible child would miss that activation.
fn navigation(
    lang: Lang,
    root: &adw::ToolbarView,
    request: &Rc<Cell<Option<Request>>>,
    back: &gtk::Button,
) -> [gtk::ToggleButton; 3] {
    let bar = gtk::Box::new(Orientation::Horizontal, 4);
    bar.add_css_class("toolbar");
    bar.set_homogeneous(true);
    let tabs = [
        (Page::Home, lang.tr("Home", "Accueil"), "go-home-symbolic"),
        (
            Page::History,
            lang.tr("History", "Historique"),
            "document-open-recent-symbolic",
        ),
        (
            Page::Profiles,
            lang.tr("Saved settings", "Réglages mémorisés"),
            "folder-symbolic",
        ),
    ]
    .map(|(page, title, icon)| {
        let content = gtk::Box::new(Orientation::Vertical, 2);
        content.set_valign(gtk::Align::Center);
        content.append(&gtk::Image::from_icon_name(icon));
        let text = label();
        text.set_text(title);
        text.add_css_class("caption");
        text.set_xalign(0.5);
        text.set_justify(gtk::Justification::Center);
        content.append(&text);
        let button = gtk::ToggleButton::builder()
            .child(&content)
            .hexpand(true)
            .build();
        button.add_css_class("flat");
        button.update_property(&[gtk::accessible::Property::Label(title)]);
        let pending = request.clone();
        button.connect_clicked(move |_| pending.set(Some(Request::Global(page))));
        bar.append(&button);
        button
    });
    for button in &tabs[1..] {
        button.set_group(Some(&tabs[0]));
    }
    tabs[0].set_active(true);
    root.add_bottom_bar(&clamp(&bar));

    let pending = request.clone();
    back.connect_clicked(move |_| pending.set(Some(Request::Global(Page::Home))));
    tabs
}

pub struct Panel {
    pub root: adw::ToolbarView,
    pub save: Save,
    lang: Lang,
    demo: bool,
    title: adw::WindowTitle,
    notices: Notices,
    pages: gtk::Stack,
    tabs: [gtk::ToggleButton; 3],
    page: Page,
    home: Home,
    profiles: Profiles,
    history: History,
    request: Rc<Cell<Option<Request>>>,
    back: gtk::Button,
    origin: glib::WeakRef<gtk::Widget>,
    changed: Rc<Cell<bool>>,
    current: Option<Update>,
}

fn use_window_title(title: &adw::WindowTitle) {
    if let Some(window) = title.root().and_downcast::<gtk::Window>()
        && let Some(name) = window.title()
    {
        title.set_title(&name);
    }
}

impl Panel {
    pub fn new(lang: Lang, send: SendCommand) -> Self {
        let root = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let title = adw::WindowTitle::new("Volume Scout", lang.loading());
        // Respect the host window's title, including a demo designation.
        title.connect_root_notify(use_window_title);
        header.set_title_widget(Some(&title));
        root.add_top_bar(&header);

        let changed = Rc::new(Cell::new(true));
        let save = Save::default();
        let request = Rc::new(Cell::new(None));
        let pending = request.clone();
        let navigate: Navigate = Rc::new(move |to| pending.set(Some(Request::Context(to))));
        let home = Home::new(lang, send.clone(), save.clone(), &changed, navigate);
        let profiles = Profiles::new(lang, send);
        let history = History::new(lang);
        let pages = gtk::Stack::builder()
            .vexpand(true)
            .vhomogeneous(false)
            .hhomogeneous(false)
            .build();
        pages.add_child(&home.root);
        pages.add_child(&history.root);
        pages.add_child(&profiles.root);
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text(lang.tr("Back to Home", "Retour à l’accueil"))
            .visible(false)
            .build();
        header.pack_start(&back);
        let tabs = navigation(lang, &root, &request, &back);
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
            tabs,
            page: Page::Home,
            home,
            profiles,
            history,
            request,
            back,
            origin: glib::WeakRef::new(),
            changed,
            current: None,
        }
    }

    // A disabled button can leave focus outside the toolbar. Bubble at the
    // window so entries get first use of keys and navigation still works.
    pub fn navigation_keys(&self) -> gtk::EventControllerKey {
        let pending = self.request.clone();
        let back = self.back.clone();
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            use gdk::{Key, ModifierType as Mod};
            let page = match (modifiers & gtk::accelerator_get_default_mod_mask(), key) {
                (Mod::CONTROL_MASK, Key::_1) => Page::Home,
                (Mod::CONTROL_MASK, Key::_2) => Page::History,
                (Mod::CONTROL_MASK, Key::_3) => Page::Profiles,
                (Mod::ALT_MASK, Key::Left) if back.get_visible() => Page::Home,
                _ => return glib::Propagation::Proceed,
            };
            pending.set(Some(Request::Global(page)));
            glib::Propagation::Stop
        });
        keys
    }

    pub fn set_demo(&mut self) {
        self.demo = true;
        self.changed.set(true);
    }

    pub fn failed(&self, error: StartError) {
        self.title.set_subtitle("");
        self.notices.show(self.lang.startup(error), "", false);
        self.pages.set_sensitive(false);
        for tab in &self.tabs {
            tab.set_sensitive(false);
        }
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
        // Navigation uses the latest snapshot, even if the origin closed
        // between activation and this tick. No callback borrows the panel.
        let Some((update, request)) =
            next_frame(self.current.as_ref(), &self.changed, &self.request)
        else {
            return;
        };
        let mut restore = None;
        if let Some(request) = request {
            let page = request.page();
            let scoped = matches!(request, Request::Context(_));
            if scoped {
                let focus = self
                    .root
                    .root()
                    .and_then(|root| root.focus())
                    .filter(|widget| widget.is_ancestor(&self.home.root));
                self.origin.set(focus.as_ref());
            }
            match request {
                Request::Context(Destination::Journal(id, name, opening)) => {
                    self.history.show_app(id, &name, opening);
                }
                Request::Context(Destination::Settings(app, opening)) => {
                    self.profiles.show_context(update, app, opening);
                }
                Request::Global(_) => {
                    if self.back.get_visible() {
                        match self.page {
                            Page::History => self.history.clear_app(),
                            Page::Profiles => self.profiles.clear_context(),
                            Page::Home => {}
                        }
                        if page == Page::Home {
                            restore = self.origin.upgrade();
                        }
                        self.origin.set(None);
                        self.back.set_visible(false);
                        use_window_title(&self.title);
                    }
                }
            }
            self.page = page;
            self.tabs[page as usize].set_active(true);
            self.pages.set_visible_child(match page {
                Page::Home => self.home.root.upcast_ref::<gtk::Widget>(),
                Page::History => self.history.root.upcast_ref(),
                Page::Profiles => self.profiles.root.upcast_ref(),
            });
            if scoped {
                self.title.set_title("Volume Scout");
                self.back.set_visible(true);
                self.back.grab_focus();
            }
        }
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
        match self.page {
            Page::Home => self.home.update(update),
            Page::Profiles => self.profiles.update(update),
            Page::History => self.history.update(update),
        }
        // The original opening may have vanished during the round trip.
        if let Some(widget) = restore
            && widget.is_mapped()
            && widget.is_sensitive()
        {
            widget.grab_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::Demo;

    #[test]
    fn navigation_waits_for_data_and_applies_once_per_activation() {
        let update = Demo::new(Lang::Fr).take().unwrap();
        let changed = Cell::new(true);
        let pending = Cell::new(Some(Request::Global(Page::Profiles)));
        let next = |frame| next_frame(frame, &changed, &pending);
        assert!(next(None).is_none());
        assert!(matches!(
            next(Some(&update)),
            Some((_, Some(Request::Global(Page::Profiles))))
        ));
        assert!(next(Some(&update)).is_none());
        let id = update.snapshot.apps[0].id;
        pending.set(Some(Request::Context(Destination::Journal(
            id,
            "Radio".into(),
            Some(PlaybackId(11)),
        ))));
        let (_, Some(request)) = next(Some(&update)).unwrap() else {
            panic!()
        };
        assert!(request.page() == Page::History);
        assert!(
            matches!(request, Request::Context(Destination::Journal(app, _, Some(PlaybackId(11)))) if app == id)
        );
        changed.set(true);
        assert!(matches!(next(Some(&update)), Some((_, None))));
        pending.set(Some(Request::Global(Page::History)));
        assert!(matches!(
            next(Some(&update)),
            Some((_, Some(Request::Global(Page::History))))
        ));
    }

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
