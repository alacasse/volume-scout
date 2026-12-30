//! Window actions, native dialogs and the confirmation of a language restart.
use crate::{
    APP_ID, Ui,
    common::{accessible_label, label},
    demo,
    window::Panel,
};
use adw::prelude::*;
use gtk::gio;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[cfg(feature = "adw-1-5")]
use adw::{AboutDialog as About, AlertDialog as Alert, PreferencesDialog as Preferences};
#[cfg(not(feature = "adw-1-5"))]
use adw::{AboutWindow as About, MessageDialog as Alert, PreferencesWindow as Preferences};

pub(crate) struct Dialogs {
    button: gtk::MenuButton,
    pub active: RefCell<Option<gtk::Widget>>,
    pub restart: RefCell<Option<Alert>>,
    pub rows: RefCell<Option<Rc<Rows>>>,
    warned: Cell<bool>,
}

pub(crate) struct Rows {
    pub appearance: adw::ComboRow,
    pub language: adw::ComboRow,
    ids: RefCell<Vec<String>>,
    error: gtk::Label,
    syncing: Cell<bool>,
}

const SCHEMES: [&str; 3] = ["system", "light", "dark"];

impl Dialogs {
    pub fn new(window: &adw::ApplicationWindow, header: &adw::HeaderBar, ui: &Ui) -> Self {
        let menu = gio::Menu::new();
        for (name, title) in [
            ("preferences", ui.tr.tr("Preferences")),
            ("shortcuts", ui.tr.tr("Keyboard Shortcuts")),
            ("about", ui.tr.tr("About Volume Scout")),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let weak = ui.panel.clone();
            action.connect_activate(move |_, _| {
                if let Some(panel) = weak.upgrade() {
                    panel.dialogs.open(&panel, name);
                }
            });
            window.add_action(&action);
            menu.append(Some(title), Some(&format!("win.{name}")));
        }
        if let Some(app) = window.application() {
            app.set_accels_for_action("win.preferences", &["<Control>comma"]);
            app.set_accels_for_action("win.shortcuts", &["<Control>question"]);
        }
        let title = ui.tr.tr("Main Menu");
        let button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu)
            .primary(true)
            .tooltip_text(title)
            .has_frame(false)
            .build();
        accessible_label(&button, title);
        button.add_css_class("vs-header-action");
        header.pack_end(&button);
        Self {
            button,
            active: RefCell::default(),
            restart: RefCell::default(),
            rows: RefCell::default(),
            warned: Cell::default(),
        }
    }

    pub fn opened(&self) -> bool {
        self.active.borrow().is_some() || self.restart.borrow().is_some()
    }

    fn open(&self, panel: &Panel, name: &str) {
        if self.opened() {
            return;
        }
        self.button.popdown();
        let widget: gtk::Widget = match name {
            "about" => {
                let about = About::new();
                let session = panel.session.borrow();
                let settings = &session.startup;
                about.set_application_name("Volume Scout");
                about.set_application_icon(APP_ID);
                about.set_version(&settings.version.replace('\0', "�"));
                if settings.license == "MIT" {
                    about.set_license_type(gtk::License::MitX11);
                } else {
                    about.set_license(&settings.license.replace('\0', "�"));
                }
                about.upcast()
            }
            "preferences" => self.preferences(panel).upcast(),
            "shortcuts" => shortcuts(&panel.ui),
            _ => return,
        };
        self.active.replace(Some(widget.clone()));
        let weak = panel.ui.panel.clone();
        widget.connect_unmap(move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.dialogs.active.take();
                panel.dialogs.rows.take();
                panel.window.remove_css_class("vs-narrow-dialog");
            }
        });
        if let Some(window) = widget.downcast_ref::<gtk::Window>() {
            transient(window, panel.window.upcast_ref());
        }
        #[cfg(feature = "adw-1-5")]
        if let Some(dialog) = widget.downcast_ref::<adw::Dialog>() {
            if let Some(surface) = panel.window.surface() {
                let weak = panel.window.downgrade();
                let fit = move |surface: &gtk::gdk::Surface| {
                    if let Some(window) = weak.upgrade() {
                        if surface.width() < 370 {
                            window.add_css_class("vs-narrow-dialog");
                        } else {
                            window.remove_css_class("vs-narrow-dialog");
                        }
                    }
                };
                fit(&surface);
                let handler = Cell::new(Some(surface.connect_width_notify(fit)));
                dialog.connect_unmap(move |_| {
                    if let Some(id) = handler.take() {
                        surface.disconnect(id);
                    }
                });
            }
            dialog.present(Some(&panel.window));
        }
    }

    fn preferences(&self, panel: &Panel) -> Preferences {
        let tr = panel.ui.tr;
        let dialog = Preferences::builder()
            .title(tr.tr("Preferences"))
            .search_enabled(false)
            .build();
        let page = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::builder()
            .title(tr.tr("Interface"))
            .build();
        dialog.add(&page);
        page.add(&group);
        let system = tr.tr("Follow System");
        let mut ids = vec!["system".to_owned()];
        let mut names = vec![system.to_owned()];
        {
            let session = panel.session.borrow();
            for item in &session.startup.languages {
                ids.push(item.id.clone());
                names.push(item.name.replace('\0', "�"));
            }
        }
        let row = |name: &str, title: &str, choices: &[&str]| {
            let model = gtk::StringList::new(choices);
            let row = adw::ComboRow::builder()
                .title(title)
                .use_subtitle(true)
                .use_markup(false)
                .model(&model)
                .build();
            row.set_widget_name(name);
            group.add(&row);
            row
        };
        let appearance = row(
            "appearance",
            tr.tr("Appearance"),
            &[system, tr.tr("Light"), tr.tr("Dark")],
        );
        let language = row(
            "language",
            tr.tr("Language"),
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let note = if panel.ui.demo {
            tr.tr("In the demo, this choice is temporary. The current language stays the same.")
        } else {
            tr.tr("Language changes take effect the next time you open Volume Scout.")
        };
        language.update_property(&[gtk::accessible::Property::Description(note)]);
        let explanation = label(note);
        explanation.set_css_classes(&["dim-label", "caption"]);
        explanation.set_margin_top(6);
        group.add(&explanation);
        let error = label("");
        error.set_selectable(true);
        error.add_css_class("error");
        group.add(&error);
        let rows = Rc::new(Rows {
            appearance,
            language,
            ids: RefCell::new(ids),
            error,
            syncing: Cell::default(),
        });
        self.rows.replace(Some(rows.clone()));
        self.sync(panel);
        for row in [&rows.appearance, &rows.language] {
            let weak = panel.ui.panel.clone();
            row.connect_selected_notify(move |_| {
                let Some(panel) = weak.upgrade() else { return };
                let Some(rows) = panel.dialogs.rows.borrow().clone() else {
                    return;
                };
                if rows.syncing.get() {
                    return;
                }
                let Some(scheme) = SCHEMES.get(rows.appearance.selected() as usize) else {
                    return;
                };
                let Some(lang) = rows
                    .ids
                    .borrow()
                    .get(rows.language.selected() as usize)
                    .cloned()
                else {
                    return;
                };
                panel.session.borrow_mut().choose(scheme, &lang);
                panel.preferences();
            });
        }
        dialog
    }

    pub fn sync(&self, panel: &Panel) {
        let Some(rows) = self.rows.borrow().clone() else {
            return;
        };
        let (appearance, language, error, editable) = {
            let s = panel.session.borrow();
            (
                s.appearance.clone(),
                s.language.clone(),
                s.failed.clone().or_else(|| s.error.clone()),
                s.startup.editable && s.failed.is_none(),
            )
        };
        rows.syncing.set(true);
        rows.appearance.set_sensitive(editable);
        rows.language.set_sensitive(editable);
        if let Some(i) = SCHEMES.iter().position(|&v| v == appearance) {
            rows.appearance.set_selected(i as u32);
        }
        // A pending save may fail after Preferences was closed and reopened.
        // The confirmed language can be absent from the installed catalogs.
        let selected = rows.ids.borrow().iter().position(|id| *id == language);
        let index = selected.unwrap_or_else(|| {
            let code = language.replace('\0', "�");
            let index = rows.ids.borrow().len();
            rows.ids.borrow_mut().push(language);
            let model = rows
                .language
                .model()
                .and_downcast::<gtk::StringList>()
                .unwrap();
            model.append(&panel.ui.tr.fmt("Unavailable ({code})", &[("code", &code)]));
            index
        });
        rows.language.set_selected(index as u32);
        rows.error
            .set_text(&error.as_deref().unwrap_or("").replace('\0', "�"));
        rows.error.set_visible(error.is_some());
        rows.syncing.set(false);
    }

    pub fn busy(&self, panel: &Panel) {
        let busy = panel.session.borrow().restarting;
        panel.window.set_sensitive(!busy);
        if let Some(active) = self.active.borrow().as_ref() {
            active.set_sensitive(!busy);
        }
        if !busy && let Some(rows) = self.rows.borrow().as_ref() {
            rows.language.grab_focus();
        }
    }

    pub fn offer_restart(&self, panel: &Panel) {
        if panel.ui.demo || self.restart.borrow().is_some() {
            return;
        }
        let tr = panel.ui.tr;
        let dialog = Alert::builder()
            .heading(tr.tr("Restart Volume Scout?"))
            .build();
        dialog.add_css_class("vs-restart");
        dialog.add_response("later", tr.tr("Later"));
        dialog.add_response("restart", tr.tr("Restart Now"));
        dialog.set_default_response(Some("later"));
        dialog.set_close_response("later");
        self.restart.replace(Some(dialog.clone()));
        self.update_restart(panel);
        let weak = panel.ui.panel.clone();
        dialog.connect_response(None, move |dialog, response| {
            let Some(panel) = weak.upgrade() else { return };
            let dialogs = &panel.dialogs;
            if dialogs.restart.borrow().as_ref() != Some(dialog) {
                return;
            }
            dialogs.restart.take();
            if response == "restart" && panel.session.borrow_mut().restart(dialogs.warned.get()) {
                dialogs.busy(&panel);
            }
        });
        #[cfg(feature = "adw-1-5")]
        dialog.present(Some(&panel.window));
        #[cfg(not(feature = "adw-1-5"))]
        {
            let parent = self
                .active
                .borrow()
                .clone()
                .and_then(|a| a.downcast::<gtk::Window>().ok())
                .unwrap_or_else(|| panel.window.clone().upcast());
            transient(dialog.upcast_ref(), &parent);
        }
    }

    pub fn update_restart(&self, panel: &Panel) {
        let Some(dialog) = self.restart.borrow().clone() else {
            return;
        };
        let tr = panel.ui.tr;
        let mut body = tr
            .tr("Language changes take effect the next time you open Volume Scout.")
            .to_owned();
        let recent = panel
            .session
            .borrow()
            .frame
            .as_ref()
            .is_some_and(|f| !f.recent.is_empty());
        if recent {
            body.push_str("\n\n");
            body.push_str(tr.tr("Restarting will clear this session’s journal events. Imported history will be preserved."));
        }
        if dialog.body().as_str() == body {
            return;
        }
        dialog.set_body(&body);
        self.warned.set(false);
        if recent {
            // A click queued before the new text has been painted is still unwarned.
            // The backend will require fresh confirmation in that case.
            let weak = panel.ui.panel.clone();
            dialog.add_tick_callback(move |alert, _| {
                let weak = weak.clone();
                let alert = alert.downgrade();
                let body = body.clone();
                glib::idle_add_local_once(move || {
                    if let (Some(panel), Some(alert)) = (weak.upgrade(), alert.upgrade())
                        && alert.is_mapped()
                        && panel.dialogs.restart.borrow().as_ref() == Some(&alert)
                        && alert.body().as_str() == body
                    {
                        panel.dialogs.warned.set(true);
                    }
                });
                glib::ControlFlow::Break
            });
        }
    }
}

fn transient(window: &gtk::Window, parent: &gtk::Window) {
    window.set_transient_for(Some(parent));
    window.set_destroy_with_parent(true);
    window.set_modal(true);
    window.present();
}

fn shortcuts(ui: &Ui) -> gtk::Widget {
    let tr = ui.tr;
    let mut sections = vec![(
        tr.tr("Navigation"),
        vec![
            ("<Control>1".to_owned(), tr.tr("Home")),
            ("<Control>2".into(), tr.tr("History")),
            ("<Control>3".into(), tr.tr("Saved settings")),
            ("<Alt>Left".into(), tr.tr("Back to Home")),
            ("<Control>f".into(), tr.tr("Find in History")),
            ("Escape".into(), tr.tr("Return to the event list")),
            ("F10".into(), tr.tr("Main Menu")),
            ("<Control>comma".into(), tr.tr("Preferences")),
            ("<Control>question".into(), tr.tr("Keyboard Shortcuts")),
        ],
    )];
    if ui.demo {
        let mut rows = vec![("<Control>s".to_owned(), tr.tr("Add Studio"))];
        for (key, _, title) in demo::shortcuts(tr) {
            rows.push((format!("<Control>{}", key.to_lowercase()), title));
        }
        sections.push((tr.tr("Demo"), rows));
    }
    #[cfg(feature = "adw-1-8")]
    {
        let dialog = adw::ShortcutsDialog::new();
        for (name, rows) in sections {
            let section = adw::ShortcutsSection::new(Some(name));
            for (accel, title) in rows {
                section.add(adw::ShortcutsItem::new(title, &accel));
            }
            dialog.add(section);
        }
        dialog.upcast()
    }
    #[cfg(not(feature = "adw-1-8"))]
    {
        // The public GTK methods to append sections and groups require 4.14.
        use glib::markup_escape_text as escape;
        use std::fmt::Write;
        let mut xml = String::from(
            r#"<interface><object class="GtkShortcutsWindow" id="keys"><child><object class="GtkShortcutsSection">"#,
        );
        for (name, rows) in sections {
            write!(
                xml,
                r#"<child><object class="GtkShortcutsGroup"><property name="title">{}</property>"#,
                escape(name)
            )
            .unwrap();
            for (accel, title) in rows {
                write!(xml,r#"<child><object class="GtkShortcutsShortcut"><property name="title">{}</property><property name="accelerator">{}</property></object></child>"#,escape(title),escape(&accel)).unwrap();
            }
            xml.push_str("</object></child>");
        }
        xml.push_str("</object></child></object></interface>");
        gtk::Builder::from_string(&xml)
            .object::<gtk::Window>("keys")
            .unwrap()
            .upcast()
    }
}
