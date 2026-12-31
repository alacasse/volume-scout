use crate::{
    common,
    demo::Demo,
    dialogs::Dialogs,
    history::History,
    home::Home,
    i18n::Lang,
    navigation::Navigation,
    profiles::Profiles,
    session::{Event, Session},
    wire,
};
use adw::prelude::*;
use gtk::gdk;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Journal {
    pub app_id: wire::AppId,
    pub name: String,
    pub opening: Option<wire::OpeningId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lookup {
    pub app_id: Option<wire::AppId>,
    pub opening: Option<wire::OpeningId>,
}

pub(crate) enum Intent {
    Favorite(wire::AppId, bool),
    Refresh,
    Journal(Journal),
    Lookup(Lookup),
    Home,
    History,
    Profiles,
}

/// Widgets can request actions and a redraw without owning their window.
#[derive(Clone)]
pub(crate) struct Ui {
    pub tr: Lang,
    pub demo: bool,
    pub panel: Weak<Panel>,
    #[cfg(test)]
    test: Option<Rc<TestUi>>,
}

#[cfg(test)]
struct TestUi {
    send: Box<dyn Fn(Intent) -> bool>,
    saving: Cell<bool>,
    root: glib::WeakRef<adw::ToolbarView>,
}

#[cfg(test)]
impl Ui {
    pub fn for_test(tr: Lang, send: impl Fn(Intent) -> bool + 'static) -> Self {
        Self {
            tr,
            demo: true,
            panel: Weak::new(),
            test: Some(Rc::new(TestUi {
                send: Box::new(send),
                saving: Cell::default(),
                root: glib::WeakRef::new(),
            })),
        }
    }
    pub fn test_root(&self) -> adw::ToolbarView {
        let root = &self.test.as_ref().unwrap().root;
        root.upgrade().unwrap_or_else(|| {
            let view = adw::ToolbarView::new();
            root.set(Some(&view));
            view
        })
    }
    pub fn set_saving(&self, saving: bool) {
        self.test.as_ref().unwrap().saving.set(saving);
    }
}

impl Ui {
    pub fn send(&self, intent: Intent) -> bool {
        #[cfg(test)]
        if let Some(test) = &self.test {
            return (test.send)(intent);
        }
        let Some(panel) = self.panel.upgrade() else {
            return false;
        };
        if panel.session.borrow().failed.is_some() {
            return false;
        }
        match intent {
            Intent::Favorite(app, value) => {
                if !panel.session.borrow_mut().favorite(app, value) {
                    return false;
                }
                panel.nav.subtitle.set_text(self.tr.tr("Saving favorites…"));
            }
            Intent::Refresh => return panel.session.borrow_mut().refresh(),
            next => panel.request.set(Some(next)),
        }
        self.refresh();
        true
    }

    pub fn refresh(&self) {
        let Some(panel) = self.panel.upgrade() else {
            return;
        };
        if panel.idle.borrow().is_some() || panel.session.borrow().frame.is_none() {
            return;
        }
        let weak = self.panel.clone();
        let id = glib::idle_add_local_once(move || {
            if let Some(panel) = weak.upgrade() {
                panel.idle.take();
                panel.render(false);
            }
        });
        panel.idle.replace(Some(id));
    }

    pub fn refresh_pending(&self) -> bool {
        self.panel
            .upgrade()
            .is_some_and(|panel| panel.session.borrow().refresh_pending())
    }

    pub fn saving(&self) -> bool {
        #[cfg(test)]
        if let Some(test) = &self.test {
            return test.saving.get();
        }
        self.panel
            .upgrade()
            .is_some_and(|p| p.session.borrow().saving)
    }
    fn root(&self) -> Option<adw::ToolbarView> {
        #[cfg(test)]
        if let Some(test) = &self.test {
            return test.root.upgrade();
        }
        self.panel.upgrade().map(|p| p.root.clone())
    }
    pub fn segmented(&self) -> bool {
        self.root().is_some_and(|r| r.has_css_class("vs-terminal"))
    }
    pub fn ink(&self) -> gdk::RGBA {
        self.root().map_or(gdk::RGBA::BLACK, |r| r.color())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Home,
    History,
    Profiles,
}

pub(crate) struct Panel {
    pub window: adw::ApplicationWindow,
    pub session: RefCell<Session>,
    pub ui: Ui,
    pub root: adw::ToolbarView,
    pub nav: Navigation,
    pub dialogs: Dialogs,
    pub demo: Option<Demo>,
    pub stack: gtk::Stack,
    pub home: Home,
    history: History,
    profiles: Profiles,
    pub page: Cell<Page>,
    visited: Cell<[bool; 3]>,
    origin: glib::WeakRef<gtk::Widget>,
    request: Cell<Option<Intent>>,
    idle: RefCell<Option<glib::SourceId>>,
    pub notices: gtk::ScrolledWindow,
    pub errors: common::Notice,
    pub profile: common::Notice,
    action_error: RefCell<Option<String>>,
    saves: Cell<u64>,
}

fn appearance(choice: &str) {
    adw::StyleManager::default().set_color_scheme(match choice {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    });
}

impl Panel {
    pub fn new(app: &adw::Application, session: Session, tr: Lang) -> Rc<Self> {
        appearance(&session.appearance);
        let panel = Rc::new_cyclic(|weak| {
            let ui = Ui {
                tr,
                demo: session.demo,
                panel: weak.clone(),
                #[cfg(test)]
                test: None,
            };
            let root = adw::ToolbarView::new();
            let window = adw::ApplicationWindow::builder()
                .application(app)
                .title(if ui.demo {
                    tr.tr("Volume Scout — Demo")
                } else {
                    "Volume Scout"
                })
                .default_width(920)
                .default_height(740)
                .content(&root)
                .build();
            common::panel_style(&root);
            let nav = Navigation::new(&window, &root, &ui);
            let dialogs = Dialogs::new(&window, &nav.header, &ui);
            let demo = ui.demo.then(|| Demo::new(&window, &nav.header, &ui));
            let messages = gtk::Box::new(gtk::Orientation::Vertical, 6);
            common::inset(&messages);
            messages.set_margin_bottom(4);
            let errors = common::Notice::new();
            let profile = common::Notice::new();
            messages.append(&errors.row);
            messages.append(&profile.row);
            let notices = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .max_content_height(108)
                .propagate_natural_height(true)
                .child(&messages)
                .visible(false)
                .build();
            let stack = gtk::Stack::builder()
                .vexpand(true)
                .hhomogeneous(false)
                .vhomogeneous(false)
                .build();
            let home = Home::new(ui.clone());
            let history = History::new(ui.clone());
            let profiles = Profiles::new(ui.clone());
            stack.add_named(&home.root(), Some("home"));
            stack.add_named(&history.root(), Some("history"));
            stack.add_named(&profiles.root(), Some("profiles"));
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&notices);
            content.append(&stack);
            root.set_content(Some(&content));
            Self {
                window,
                session: RefCell::new(session),
                ui,
                root,
                nav,
                dialogs,
                demo,
                stack,
                home,
                history,
                profiles,
                page: Cell::new(Page::Home),
                visited: Cell::default(),
                origin: glib::WeakRef::new(),
                request: Cell::default(),
                idle: RefCell::default(),
                notices,
                errors,
                profile,
                action_error: RefCell::default(),
                saves: Cell::default(),
            }
        });
        let weak = Rc::downgrade(&panel);
        panel.window.connect_close_request(move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.session.borrow_mut().close();
            }
            glib::Propagation::Stop
        });
        panel.warnings();
        panel
    }

    fn switch(&self, intent: Intent, frame: &Rc<wire::Update>) -> Option<gtk::Widget> {
        if self.page.get() == Page::Profiles {
            self.profiles.remember_focus();
        }
        let context = matches!(intent, Intent::Journal(_) | Intent::Lookup(_));
        let mut restore = None;
        if context {
            let focus = RootExt::focus(&self.window).filter(|w| w.is_ancestor(&self.home.root()));
            self.origin.set(focus.as_ref());
        } else if self.nav.back.is_visible() {
            match self.page.get() {
                Page::History => self.history.navigate(None),
                Page::Profiles => self.profiles.navigate(None, frame.clone()),
                Page::Home => {}
            }
            if matches!(intent, Intent::Home) {
                restore = self.origin.upgrade();
            }
            self.origin.set(None);
        }
        let next = match intent {
            Intent::Home => Page::Home,
            Intent::History => Page::History,
            Intent::Profiles => Page::Profiles,
            Intent::Journal(scope) => {
                self.history.navigate(Some(scope));
                Page::History
            }
            Intent::Lookup(scope) => {
                self.profiles.navigate(Some(scope), frame.clone());
                Page::Profiles
            }
            _ => unreachable!("only navigation intents are queued"),
        };
        self.page.set(next);
        self.nav.tabs[next as usize].set_active(true);
        self.stack.set_visible_child_name(match next {
            Page::Home => "home",
            Page::History => "history",
            Page::Profiles => "profiles",
        });
        self.nav.back.set_visible(context);
        if context {
            self.nav.back.grab_focus();
        } else if next == Page::Profiles {
            self.profiles.restore_focus();
        }
        restore
    }

    pub fn render(&self, fresh: bool) {
        if self.session.borrow().failed.is_some() {
            return;
        }
        let Some(frame) = self.session.borrow().frame.clone() else {
            return;
        };
        let restore = self
            .request
            .take()
            .and_then(|request| self.switch(request, &frame));
        // GTK picks a focus target before the first update. Enabling Refresh
        // before that visit would turn the first Space into an unintended scan.
        // After a visit, even hidden pages must forget stale selections.
        let current = self.page.get();
        let mut visited = self.visited.get();
        visited[current as usize] = true;
        self.visited.set(visited);
        let should_update = |page: Page| current == page || (fresh && visited[page as usize]);
        if should_update(Page::Home) {
            self.home.update(frame.clone());
        }
        if should_update(Page::History) {
            self.history.update(frame.clone());
        }
        if should_update(Page::Profiles) {
            self.profiles.update(frame.clone());
        }
        if let Some(origin) = restore.filter(|w| w.is_mapped() && w.is_sensitive()) {
            origin.grab_focus();
        }
        #[cfg(test)]
        if fresh {
            crate::bench::applied(&frame);
        }
    }

    fn warnings(&self) {
        let (message, frame) = {
            let s = self.session.borrow();
            let action = self.action_error.borrow();
            let text = [
                s.error.as_deref(),
                s.failed.as_deref(),
                action.as_deref(),
                s.frame.as_ref().map(|f| f.warnings.as_str()),
            ]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
            (text, s.frame.clone())
        };
        let profile = frame
            .as_ref()
            .and_then(|f| f.profile_diagnostic.as_deref())
            .unwrap_or("");
        let errors_changed = self.errors.update(&message, true);
        let profile_changed = self
            .profile
            .update(profile, !frame.as_ref().is_some_and(|f| f.profile_warning));
        if errors_changed || profile_changed {
            self.notices.vadjustment().set_value(0.0);
        }
        self.notices
            .set_visible(!message.is_empty() || !profile.is_empty());
    }

    pub fn preferences(&self) {
        let choice = self.session.borrow().appearance.clone();
        appearance(&choice);
        self.dialogs.sync(self);
        self.warnings();
    }

    pub fn updated(&self) {
        let frame = self.session.borrow().frame.clone();
        if let Some(frame) = frame {
            if self.saves.replace(frame.saves) != frame.saves && frame.save_error.is_some() {
                self.notices.vadjustment().set_value(0.0);
            }
            if !self.ui.saving() {
                self.nav
                    .subtitle
                    .set_text(&frame.status_text.replace('\0', "�"));
                self.nav
                    .subtitle
                    .set_tooltip_text(Some(&frame.status_detail.replace('\0', "�")));
            }
            self.dialogs.update_restart(self);
            if let Some(demo) = &self.demo {
                demo.sync(self);
            }
            self.action_error.take();
            self.warnings();
            if let Some(id) = self.idle.take() {
                id.remove();
            }
            self.render(true);
        }
    }

    pub fn tick(&self) {
        let events = self.session.borrow_mut().receive();
        for event in events {
            match event {
                Event::Updated => self.updated(),
                Event::Preferences => self.preferences(),
                Event::Notice(error) => {
                    self.action_error.replace(Some(error));
                    if let Some(demo) = &self.demo {
                        demo.sync(self);
                    }
                    self.warnings();
                    self.ui.refresh();
                }
                Event::OfferRestart => self.dialogs.offer_restart(self),
                Event::Restarting => self.dialogs.busy(self),
                Event::Failed => {
                    self.dialogs.busy(self);
                    self.dialogs.sync(self);
                    self.nav.subtitle.set_text("");
                    self.stack.set_sensitive(false);
                    self.nav.back.set_sensitive(false);
                    for tab in &self.nav.tabs {
                        tab.set_sensitive(false);
                    }
                    if let Some(demo) = &self.demo {
                        demo.menu.set_sensitive(false);
                    }
                    self.warnings();
                }
                Event::Quit => {
                    self.window.destroy();
                    return;
                }
            }
        }
        if self.session.borrow().poll_due() {
            #[cfg(test)]
            if crate::bench::tick(&self.window) {
                return;
            }
            self.session.borrow_mut().poll();
        }
    }
}
