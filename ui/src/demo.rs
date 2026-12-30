//! Fictional actions exist only in a demo session. The popover has its own surface.
use crate::{
    Ui,
    common::{accessible_label, follow_layout, terminal},
    i18n::Lang,
    window::Panel,
    wire::Action,
};
use adw::prelude::*;
use gtk::gdk;

pub(crate) fn shortcuts(tr: Lang) -> [(&'static str, Action, &'static str); 6] {
    [
        ("E", Action::Zen, tr.tr("Advance Zen")),
        ("G", Action::Gain, tr.tr("Gain")),
        ("P", Action::Ceiling, tr.tr("Mixing ceiling")),
        ("L", Action::Links, tr.tr("Links")),
        ("I", Action::Tracking, tr.tr("Link tracking")),
        ("O", Action::Connection, tr.tr("Connection")),
    ]
}

pub(crate) struct Demo {
    pub menu: gtk::MenuButton,
    pub studio: gtk::Button,
}

impl Demo {
    pub fn new(window: &adw::ApplicationWindow, header: &adw::HeaderBar, ui: &Ui) -> Self {
        let tr = ui.tr;
        let grid = gtk::Grid::builder()
            .row_spacing(8)
            .column_spacing(16)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        let popover = gtk::Popover::builder().child(&grid).build();
        let menu = gtk::MenuButton::builder()
            .has_frame(false)
            .popover(&popover)
            .tooltip_text(tr.tr("Demo shortcuts"))
            .build();
        menu.add_css_class("vs-header-action");
        accessible_label(&menu, tr.tr("Demo"));
        header.pack_end(&menu);
        let target = menu.clone();
        follow_layout(header, move |compact| {
            if compact {
                target.set_icon_name("applications-science-symbolic");
            } else {
                target.set_label(tr.tr("Demo"));
            }
        });
        let heading = gtk::Label::new(Some(tr.tr("Demo · Fictional data")));
        heading.add_css_class("heading");
        grid.attach(&heading, 0, 0, 2, 1);
        for (i, (letter, _, description)) in shortcuts(tr).into_iter().enumerate() {
            let key = gtk::Label::new(Some(&tr.fmt("Ctrl+{key}", &[("key", &letter)])));
            key.add_css_class("monospace");
            grid.attach(&key, 0, i as i32 + 1, 1, 1);
            grid.attach(
                &gtk::Label::builder().label(description).xalign(0.0).build(),
                1,
                i as i32 + 1,
                1,
                1,
            );
        }
        let studio = gtk::Button::builder()
            .label(tr.tr("Add Studio · 22 playbacks (Ctrl+S)"))
            .visible(false)
            .css_classes(["suggested-action"])
            .build();
        let caption = studio.child().unwrap().downcast::<gtk::Label>().unwrap();
        caption.set_wrap(true);
        caption.set_max_width_chars(24);
        caption.set_justify(gtk::Justification::Center);
        let target = ui.clone();
        studio.connect_clicked(move |_| {
            run(&target, Action::Studio);
        });
        grid.attach(&studio, 0, 7, 2, 1);
        let style = gtk::CheckButton::with_label("Terminal");
        let weak = ui.panel.clone();
        style.connect_toggled(move |button| {
            if let Some(panel) = weak.upgrade() {
                terminal(&panel.root, button.is_active());
            }
        });
        grid.attach(&style, 0, 8, 2, 1);
        for surface in [window.upcast_ref::<gtk::Widget>(), popover.upcast_ref()] {
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            let target = ui.clone();
            keys.connect_key_pressed(move |_, key, _, mods| key_pressed(&target, key, mods).into());
            surface.add_controller(keys);
        }
        Self { menu, studio }
    }

    pub fn sync(&self, panel: &Panel) {
        let studio = panel.session.borrow().can_add_studio();
        self.studio.set_visible(studio);
    }
}

fn run(ui: &Ui, action: Action) {
    if let Some(panel) = ui.panel.upgrade()
        && !panel.dialogs.opened()
        && panel.session.borrow_mut().demo(action)
        && action == Action::Studio
        && let Some(demo) = &panel.demo
    {
        demo.menu.popdown();
        demo.studio.set_visible(false);
    }
}

pub(crate) fn key_pressed(ui: &Ui, key: gdk::Key, mods: gdk::ModifierType) -> bool {
    if mods & gtk::accelerator_get_default_mod_mask() != gdk::ModifierType::CONTROL_MASK
        || ui
            .panel
            .upgrade()
            .is_none_or(|panel| panel.dialogs.opened())
    {
        return false;
    }
    let Some(letter) = key.to_unicode().map(|key| key.to_ascii_uppercase()) else {
        return false;
    };
    let action = if letter == 'S' {
        Action::Studio
    } else if let Some((_, action, _)) = shortcuts(ui.tr)
        .into_iter()
        .find(|(name, _, _)| name.starts_with(letter))
    {
        action
    } else {
        return false;
    };
    run(ui, action);
    true
}
