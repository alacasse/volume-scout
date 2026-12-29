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

fn panel_style(root: &adw::ToolbarView) {
    root.add_css_class("vs-panel");
    let css = gtk::CssProvider::new();
    css.load_from_data(r#"
    .vs-panel { font-feature-settings: "tnum"; }
    .vs-panel .vs-pill { border-radius: 99px; padding: 3px 8px; }
    .vs-panel .vs-top { min-height: 48px; padding: 0 8px; }
    .vs-panel .vs-top .title { font-weight: 750; font-size: 1.08em; }
    .vs-panel .vs-top.vs-compact { padding: 0; }
    .vs-panel .vs-top.vs-compact .title { font-size: 1em; }
    .vs-panel .vs-top.vs-compact windowcontrols button { padding: 0; min-width: 28px; }
    .vs-panel .vs-top.vs-compact .vs-header-action > button { padding: 0; }
    .vs-panel .vs-top .subtitle { font-size: 0.88em; }
    .vs-panel .vs-navbar { padding: 5px; }
    .vs-panel .vs-navbar button { padding: 5px 8px; min-height: 28px; border-radius: 9px; }
    .vs-panel .vs-navbar button.vs-compact { padding: 5px 3px; }
    .vs-panel .vs-navbar label { font-size: 0.94em; font-weight: 600; }
    .vs-panel .vs-notice { border-radius: 10px; padding: 8px 12px; }
    .vs-panel.vs-high-contrast .vs-notice { border: 1px solid currentColor; }
    .vs-panel.vs-light .vs-notice { border-radius: 0; border-left: 3px solid #995a14; }
    .vs-panel.vs-light .vs-failure { background: #f7eeeb; color: #93282c; border-color: #93282c; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-failure { background: #522c2c; color: #ffcdc5; }
    .vs-panel.vs-light .vs-notice selection { background-color: #303538; color: white; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-notice selection { background-color: #94bdff; color: #1c1d21; }
    .vs-panel .vs-home-title { font-size: 1.35em; font-weight: 750; }
    .vs-panel .vs-segments { border-radius: 11px; padding: 3px; }
    .vs-panel .vs-segments button { padding: 5px 10px; min-height: 23px; border-radius: 8px; }
    .vs-panel .vs-segments label { font-size: 0.94em; }
    .vs-panel entry.search { border-radius: 9px; min-height: 34px; }

    .vs-panel.vs-light { background-color: #fcfcfb; color: #212528; }
    .vs-panel.vs-light .vs-wash { background-color: #eceeed; color: #212528; }
    .vs-panel.vs-light .vs-accent { color: #a73509; }
    .vs-panel.vs-light .vs-muted { color: #545b60; opacity: 1; }
    .vs-panel.vs-light .vs-pill { border-radius: 3px; }
    .vs-panel.vs-light .vs-mint { background-color: #eef0f0; color: #303538; }
    .vs-panel.vs-light .vs-lilac { background-color: #e9ecef; color: #454e57; }
    .vs-panel.vs-light .vs-amber { background-color: #f8f1e4; color: #764612; }

    .vs-panel.vs-light .vs-top {
        background: #e0e2e1; color: #212528; padding: 0 4px; min-height: 47px;
        border-bottom: 1px solid #c8cbca;
    }
    .vs-panel.vs-light .vs-top .vs-logo { color: #ef510f; }
    .vs-panel.vs-light .vs-top .title { font-weight: 820; font-size: 1.16em; letter-spacing: -0.4px; margin: 0; padding: 0; }
    .vs-panel.vs-light .vs-top .subtitle {
        color: #545b60; opacity: 1; border-left: 1px solid #b3b8b6;
        margin-left: 13px; padding-left: 12px;
    }
    .vs-panel.vs-light .vs-top.vs-compact { padding: 0; min-height: 43px; }
    .vs-panel.vs-light .vs-top.vs-compact .title { font-size: 1em; }
    .vs-panel.vs-light .vs-top.vs-compact .subtitle { margin-left: 0; padding-left: 0; border: none; }
    .vs-panel.vs-light .vs-top menubutton.vs-header-action > button {
        color: #545b60; font-size: 0.94em; font-weight: 500;
    }
    .vs-panel.vs-light .vs-top windowcontrols button { padding: 0; min-width: 28px; }
    .vs-panel.vs-light .vs-top windowcontrols button:not(:hover):not(:active) > image {
        background: transparent; color: #212528;
    }
    .vs-panel.vs-light .vs-navbar { background-color: #e9ebe9; padding: 0; }
    .vs-panel.vs-light .vs-navbar button {
        border-radius: 0; padding: 3px 15px 0; margin: 0 11px;
        min-height: 45px; color: #545b60; border-bottom: 3px solid transparent;
    }
    .vs-panel.vs-light .vs-navbar button.vs-compact { margin: 0; padding: 4px 4px 2px; min-height: 42px; }
    .vs-panel.vs-light .vs-navbar button:checked {
        background: transparent; border-bottom-color: #ef510f; color: #212528;
    }
    .vs-panel.vs-light .vs-navbar button:checked label { font-weight: 730; }
    .vs-panel.vs-light .vs-navbar button:hover { background-color: alpha(black, 0.045); }
    .vs-panel.vs-light .vs-home-title { font-size: 1.55em; letter-spacing: -0.5px; }
    .vs-panel.vs-light .vs-segments { border-radius: 5px; background-color: #e6e8e7; color: #212528; }
    .vs-panel.vs-light .vs-segments button { padding: 5px 12px; min-height: 21px; border-radius: 3px; }
    .vs-panel.vs-light .vs-segments button:not(:checked) label { font-weight: 450; }
    .vs-panel.vs-light .vs-segments button:checked { color: white; background: #303538; box-shadow: none; }
    .vs-panel.vs-light .vs-segments button:checked label { font-weight: 680; }
    .vs-panel.vs-light entry.search {
        border-radius: 4px; background: white; color: #212528;
        min-height: 35px; box-shadow: inset 0 0 0 1px #b9bfbe;
    }
    .vs-panel.vs-light entry.search placeholder, .vs-panel.vs-light entry.search image { color: #545b60; opacity: 1; }
    .vs-panel.vs-light entry.search:focus-within,
    .vs-panel.vs-light .vs-navbar button:focus-visible,
    .vs-panel.vs-light .vs-top button:focus-visible,
    .vs-panel.vs-light .vs-segments button:focus-visible {
        outline: 2px solid #1e599f; outline-offset: -2px;
    }
    .vs-panel.vs-light .vs-segments button:checked:focus-visible { outline-color: white; outline-offset: -3px; }
    .vs-panel.vs-light .vs-navbar button:disabled,
    .vs-panel.vs-light .vs-segments button:disabled {
        background: transparent; color: #656b70; border-color: transparent; filter: none; opacity: 1;
    }

    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-top windowcontrols button,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-top .vs-header-action { color: white; }
    .vs-panel.vs-dark:not(.vs-high-contrast),
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-wash { background-color: #1c1d21; color: #f4f4f6; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-top { background: #27282d; color: #f4f4f6; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-top .vs-logo { color: #84dbc0; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-top .subtitle,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-muted { color: #b9bdc8; opacity: 1; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-accent { color: #94bdff; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-mint { background-color: #243b36; color: #84dbc0; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-lilac { background-color: #30355a; color: #cbd0ff; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-amber { background-color: #52331c; color: #ffcc96; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-navbar { background-color: #27282d; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-navbar button:hover,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-segments { background-color: #303238; color: #f4f4f6; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-segments button:checked,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-navbar button:checked { background: #304563; color: #f4f4f6; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-navbar button:checked image { color: #94bdff; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-navbar button:disabled label,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-segments button:disabled label { filter: none; opacity: 1; }
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-navbar button:disabled,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-segments button:disabled { color: #9fa4b0; filter: none; opacity: 1; background: transparent; }
    .vs-panel.vs-dark:not(.vs-high-contrast) entry.search { background: #303238; color: #f4f4f6; box-shadow: inset 0 0 0 1px #656872; }
    .vs-panel.vs-dark:not(.vs-high-contrast) entry.search placeholder { color: #b9bdc8; opacity: 1; }
    .vs-panel.vs-dark:not(.vs-high-contrast) entry.search:focus-within,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-navbar button:focus-visible,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-segments button:focus-visible,
    .vs-panel.vs-dark:not(.vs-high-contrast) .vs-top button:focus-visible {
        outline: 2px solid #94bdff; outline-offset: -2px;
    }
    "#);
    gtk::style_context_add_provider_for_display(
        &root.display(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    // Leave the system's high-contrast colors intact, including live changes.
    let manager = adw::StyleManager::for_display(&root.display());
    let panel = root.downgrade();
    let apply = move |style: &adw::StyleManager| {
        let Some(root) = panel.upgrade() else { return };
        for (class, enabled) in [
            ("vs-high-contrast", style.is_high_contrast()),
            ("vs-dark", style.is_dark()),
            ("vs-light", !style.is_dark() && !style.is_high_contrast()),
        ] {
            if enabled {
                root.add_css_class(class);
            } else {
                root.remove_css_class(class);
            }
        }
    };
    apply(&manager);
    manager.connect_dark_notify(apply.clone());
    manager.connect_high_contrast_notify(apply);
}

// The breakpoint owns vs-compact. Keep theme changes independent of its
// saved property values, including changes while the window is narrow.
fn follow_layout(
    root: &adw::ToolbarView,
    widget: &impl IsA<gtk::Widget>,
    update: impl Fn(bool, bool) + Clone + 'static,
) {
    let widget = widget.upcast_ref::<gtk::Widget>();
    let panel = root.downgrade();
    let apply = move |widget: &gtk::Widget| {
        if let Some(root) = panel.upgrade() {
            update(
                root.has_css_class("vs-light"),
                widget.has_css_class("vs-compact"),
            );
        }
    };
    apply(widget);
    widget.connect_css_classes_notify(apply.clone());
    let widget = widget.clone();
    root.connect_css_classes_notify(move |_| apply(&widget));
}

fn logo(root: &adw::ToolbarView) -> gtk::DrawingArea {
    let icon = gtk::DrawingArea::builder()
        .content_width(24)
        .content_height(24)
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    icon.add_css_class("vs-logo");
    let panel = root.downgrade();
    icon.set_draw_func(move |area, cr, _, _| {
        cr.set_source_color(&area.color());
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        if panel.upgrade().is_some_and(|p| p.has_css_class("vs-light")) {
            cr.set_line_width(3.);
            for (x, top, bottom) in [
                (2., 10., 15.),
                (7., 3., 21.),
                (12., 6., 18.),
                (17., 9., 15.),
                (22., 5., 19.),
            ] {
                cr.move_to(x, top);
                cr.line_to(x, bottom);
            }
        } else {
            cr.set_line_width(2.7);
            for (x, half) in [(3., 2.), (9., 8.), (15., 5.), (21., 2.)] {
                cr.move_to(x, 12. - half);
                cr.line_to(x, 12. + half);
            }
        }
        let _ = cr.stroke();
    });
    icon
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

fn scroll(content: &gtk::Box) -> gtk::ScrolledWindow {
    inset(content);
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(content)
        .build()
}

fn scale_description(lang: Lang) -> &'static str {
    lang.tr(
        "Gain gauges run from 0 to 1.5× with a mark at 1×. The mixing ceiling is separate.",
        "Gain de 0 à 1,5× sur toutes les jauges, avec un repère à 1×. Le plafond de mixage est distinct.",
    )
}

fn scale_help(lang: Lang) -> gtk::MenuButton {
    let scale = label();
    scale.set_max_width_chars(32);
    scale.set_text(scale_description(lang));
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

fn viewports(target: &gtk::Widget) -> impl Iterator<Item = gtk::Viewport> {
    std::iter::successors(target.parent(), |w| w.parent())
        .filter_map(|w| w.downcast::<gtk::Viewport>().ok())
}

// Work outwards, accounting for the inner scroll before GTK reallocates.
fn reveal_focus(target: &gtk::Widget) {
    let mut moved = 0.;
    for viewport in viewports(target) {
        if let Some(scroll) = viewport.vadjustment()
            && let Some(bounds) = target.compute_bounds(&viewport)
        {
            let old = scroll.value();
            let top = old + f64::from(bounds.y()) - moved;
            let bottom = top + f64::from(bounds.height());
            if top < old {
                scroll.set_value(top);
            } else if bottom > old + scroll.page_size() {
                scroll.set_value(bottom - scroll.page_size());
            }
            moved += scroll.value() - old;
        }
    }
}

fn track_resize(bin: &adw::BreakpointBin) {
    let Some(surface) = bin.native().and_then(|n| n.surface()) else {
        return;
    };
    // Surface notifications precede allocation. At page-size notification
    // time a previously visible button may already be outside the viewport.
    let weak = bin.downgrade();
    // Card reparenting in an idle can schedule a second allocation. Keep
    // the initial visibility decision until the last resize has settled.
    let layouts = Rc::new(Cell::new(0));
    let notify = glib::RustClosure::new_local(move |_| {
        if layouts.get() > 0 {
            layouts.set(3);
            return None;
        }
        let page = weak.upgrade()?;
        let target = page.root()?.focus()?;
        if !target.is_ancestor(&page) || !target.is_mapped() {
            return None;
        }
        let mut ancestors = viewports(&target).peekable();
        ancestors.peek()?;
        if !ancestors.all(|v| {
            target
                .compute_bounds(&v)
                .is_some_and(|b| b.y() + b.height() > 0. && b.y() < v.height() as f32)
        }) {
            return None;
        }
        layouts.set(3);
        after_layout(&page, layouts.clone());
        None
    });
    bin.watch_closure(&notify);
    for signal in ["notify::width", "notify::height"] {
        surface.connect_closure(signal, false, notify.clone());
    }
}

// Wait for both allocation and the idles that restore focus and resize
// cards. Under load several frame ticks can precede a single idle.
fn after_layout(page: &adw::BreakpointBin, layouts: Rc<Cell<u8>>) {
    page.add_tick_callback(move |page, _| {
        let page = page.downgrade();
        let layouts = layouts.clone();
        glib::idle_add_local_once(move || {
            let Some(page) = page.upgrade() else { return };
            layouts.set(layouts.get() - 1);
            // After setting an adjustment, bounds still reflect the old
            // scroll offset until GTK allocates the viewport once more.
            if layouts.get() == 1
                && let Some(target) = page.root().and_then(|r| r.focus())
                && target.is_ancestor(&page)
                && target.is_mapped()
            {
                // A heading may now be represented by the sort selector.
                reveal_focus(&target);
            }
            if layouts.get() > 0 {
                after_layout(&page, layouts);
            }
        });
        glib::ControlFlow::Break
    });
}

// A programmatic reparent is not keyboard navigation. Avoid GTK scrolling
// back to a control the user had already scrolled out of view.
fn restore_focus(target: &gtk::Widget, selection: Option<(i32, i32)>) {
    let Some(root) = target.root() else { return };
    let scrolling: Vec<_> = viewports(target)
        .filter(gtk::Viewport::is_scroll_to_focus)
        .collect();
    for viewport in &scrolling {
        viewport.set_scroll_to_focus(false);
    }
    if let Some(text) = target.downcast_ref::<gtk::Text>() {
        text.grab_focus_without_selecting();
    } else if let Some(label) = target.downcast_ref::<Label>() {
        root.set_focus(Some(target));
        if let Some((start, end)) = selection {
            label.select_region(start, end);
        }
    } else {
        target.grab_focus();
    }
    for viewport in scrolling {
        viewport.set_scroll_to_focus(true);
    }
}

fn preserve_focus(root: &adw::BreakpointBin, child: &impl IsA<gtk::Widget>) {
    root.connect_realize(track_resize);
    // Adwaita unmaps the page while changing breakpoints. A selection
    // can remain highlighted even after the scroll window has taken focus,
    // leaving Copy disconnected from the selected label.
    let pending = Rc::new(std::cell::RefCell::new(None));
    // A key or click can target the window while the page is unmapped.
    // Let explicit navigation supersede the saved focus, even then.
    let input = gtk::EventControllerLegacy::new();
    input.set_propagation_phase(gtk::PropagationPhase::Capture);
    let cancel = pending.clone();
    input.connect_event(move |_, event| {
        use gdk::EventType;
        if matches!(
            event.event_type(),
            EventType::KeyPress | EventType::ButtonPress | EventType::TouchBegin
        ) {
            cancel.take();
        }
        glib::Propagation::Proceed
    });
    let watch = input.clone();
    root.connect_map(move |bin| {
        if let Some(window) = bin.root() {
            window.add_controller(watch.clone());
        }
    });
    let cancel = pending.clone();
    root.connect_unmap(move |_| {
        cancel.take();
        if let Some(window) = input.widget() {
            window.remove_controller(&input);
        }
    });

    let saved = pending.clone();
    root.connect_current_breakpoint_notify(move |bin| {
        // Several breakpoints can be crossed before the first restore idle.
        // Do not replace the original control with GTK's temporary fallback.
        if let Some(widget) = bin
            .root()
            .and_then(|r| r.focus())
            .filter(|w| w.is_ancestor(bin))
        {
            saved.borrow_mut().get_or_insert_with(|| {
                let bounds = widget
                    .downcast_ref::<Label>()
                    .and_then(|l| l.selection_bounds());
                (widget.downgrade(), bounds)
            });
        }
    });
    child.connect_map(move |child| {
        if pending.borrow().is_none() {
            return;
        }
        let child = child.downgrade();
        let pending = pending.clone();
        // Restore before the card resize idle, which can move the widget
        // again or replace a heading with the compact sort selector.
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if child.upgrade().is_some_and(|page| page.is_mapped())
                && let Some((focus, bounds)) = pending.take()
                && let Some(widget) = focus.upgrade().filter(|w| w.is_mapped())
            {
                restore_focus(&widget, bounds);
            }
            glib::ControlFlow::Break
        });
    });
}

struct Home {
    root: adw::BreakpointBin,
    inventory: Notice,
    scale: Label,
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
        let page = gtk::Box::new(Orientation::Vertical, 9);
        let root = adw::BreakpointBin::builder()
            .child(&page)
            .vexpand(true)
            .width_request(280)
            .height_request(180)
            .build();
        let inputs = gtk::Grid::builder()
            .column_spacing(8)
            .row_spacing(6)
            .margin_top(12)
            .build();
        let heading = gtk::Box::new(Orientation::Horizontal, 2);
        let title = Label::new(Some("Applications"));
        title.add_css_class("vs-home-title");
        heading.append(&title);
        heading.append(&scale_help(lang));
        let filters = gtk::Box::new(Orientation::Horizontal, 0);
        filters.add_css_class("vs-segments");
        filters.set_halign(gtk::Align::End);
        filters.set_hexpand(true);
        let main =
            gtk::ToggleButton::with_label(lang.tr("Favorites & active", "Favoris et actives"));
        if let Some(text) = main.child().and_downcast::<Label>() {
            text.set_wrap(true);
            text.set_justify(gtk::Justification::Center);
        }
        main.add_css_class("flat");
        main.set_active(true);
        let all = gtk::ToggleButton::builder()
            .label(lang.tr("All", "Toutes"))
            .tooltip_text(lang.tr("All applications", "Toutes les applications"))
            .group(&main)
            .build();
        all.add_css_class("flat");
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
        let inventory = Notice::new();
        inventory
            .row
            .set_accessible_role(gtk::AccessibleRole::Status);
        inventory.row.set_visible(false);
        page.append(&inventory.row);

        // Reflow the same entry without reparenting it or losing focus.
        let layout = inputs.layout_manager().unwrap();
        let cell = layout.layout_child(&search);
        let cards = Cards::new(lang, send, save, navigate);
        let list = gtk::Box::new(Orientation::Vertical, 10);
        let scale = label();
        scale.add_css_class("vs-muted");
        scale.set_text(scale_description(lang));
        list.append(&scale);
        list.append(&cards.root);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vexpand(true)
            .child(&list)
            .build();
        list.set_margin_bottom(12);
        let rows = [
            inputs.upcast_ref::<gtk::Widget>(),
            inventory.row.upcast_ref(),
            list.upcast_ref(),
        ];
        for row in rows {
            row.set_margin_start(12);
            row.set_margin_end(12);
        }
        for (width, stacked) in [(680., false), (430., true)] {
            let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                width,
                adw::LengthUnit::Sp,
            ));
            let controls = layout.layout_child(&filters);
            narrow.add_setter(&controls, "column", Some(&i32::from(!stacked).to_value()));
            narrow.add_setter(&controls, "row", Some(&i32::from(stacked).to_value()));
            if stacked {
                narrow.add_setter(&filters, "halign", Some(&gtk::Align::Start.to_value()));
                narrow.add_setter(&scale, "xalign", Some(&0.5f32.to_value()));
                narrow.add_setter(
                    &scale,
                    "justify",
                    Some(&gtk::Justification::Center.to_value()),
                );
            }
            narrow.add_setter(&cell, "row", Some(&(1 + i32::from(stacked)).to_value()));
            narrow.add_setter(&cell, "column", Some(&0.to_value()));
            narrow.add_setter(&cell, "column-span", Some(&2.to_value()));
            for row in rows {
                narrow.add_setter(row, "margin-start", Some(&6.to_value()));
                narrow.add_setter(row, "margin-end", Some(&6.to_value()));
            }
            narrow.add_setter(
                &scale,
                "label",
                Some(
                    &lang
                        .tr(
                            "Gain 0–1.5× · Mark at 1× · Separate ceiling",
                            "Gain de 0 à 1,5× · Repère à 1× · Plafond distinct",
                        )
                        .to_value(),
                ),
            );
            root.add_breakpoint(narrow);
        }
        preserve_focus(&root, &page);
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
            inventory,
            scale,
            all,
            search,
            cards,
            scroll,
            main_position,
            all_position,
        }
    }

    fn update(&mut self, lang: Lang, update: &Update) {
        // Keep the explanation visible even when the user has scrolled
        // through a long list of known applications.
        let message = match update.status {
            ConnectionStatus::Offline => lang.tr(
                "Connection unavailable. Application activity is unknown until the next complete inventory.",
                "Connexion indisponible. L’activité des applications reste inconnue jusqu’au prochain inventaire complet.",
            ),
            ConnectionStatus::MissingSocket => lang.tr(
                "Cannot locate the PipeWire socket. Application activity is unknown until the next complete inventory.",
                "Emplacement du socket PipeWire inconnu. L’activité des applications reste inconnue jusqu’au prochain inventaire complet.",
            ),
            ConnectionStatus::Discovering => lang.tr(
                "Checking for playbacks. Application activity is unknown until the inventory is complete.",
                "Recherche des flux en cours. L’activité des applications reste inconnue tant que l’inventaire est incomplet.",
            ),
            ConnectionStatus::Ready => "",
        };
        self.inventory.update(message, false);
        self.scale.set_visible(message.is_empty());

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
struct Notice {
    row: gtk::Box,
    icon: gtk::Image,
    text: Label,
}

impl Notice {
    fn new() -> Self {
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        row.add_css_class("vs-notice");
        let icon = gtk::Image::new();
        icon.set_valign(gtk::Align::Start);
        let text = label();
        // Let GTK pick the initial focus before making the message
        // selectable. Otherwise it can select the entire diagnostic,
        // including on startup failure when the pages are disabled.
        text.connect_map(|label| {
            if !label.is_selectable() {
                let label = label.clone();
                glib::idle_add_local_once(move || label.set_selectable(true));
            }
        });
        text.set_hexpand(true);
        row.append(&icon);
        row.append(&text);
        Self { row, icon, text }
    }

    fn update(&self, message: &str, blocking: bool) -> bool {
        self.row.set_visible(!message.is_empty());
        let changed = self.text.text() != message;
        if changed {
            self.text.set_text(message);
        }
        let (style, icon) = if blocking {
            ("vs-failure", "dialog-error-symbolic")
        } else {
            ("vs-amber", "dialog-warning-symbolic")
        };
        if !self.row.has_css_class(style) {
            self.row.set_css_classes(&["vs-notice", style]);
            self.icon.set_icon_name(Some(icon));
        }
        changed
    }
}

struct Notices {
    root: gtk::ScrolledWindow,
    errors: Notice,
    profile: Notice,
}

impl Notices {
    fn new() -> Self {
        let content = gtk::Box::new(Orientation::Vertical, 6);
        inset(&content);
        content.set_margin_bottom(4);
        let errors = Notice::new();
        let profile = Notice::new();
        content.append(&errors.row);
        content.append(&profile.row);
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
        let errors_changed = self.errors.update(&errors, true);
        let profile_changed = self.profile.update(profile, blocking);
        if errors_changed || profile_changed {
            self.root.vadjustment().set_value(0.);
        }
        self.root
            .set_visible(!errors.is_empty() || !profile.is_empty());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    History,
    Profiles,
}

fn tab_icon(page: Page) -> gtk::DrawingArea {
    let icon = gtk::DrawingArea::builder()
        .content_width(18)
        .content_height(18)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    icon.set_draw_func(move |area, cr, width, height| {
        cr.set_source_color(&area.color());
        cr.scale(width as f64 / 24., height as f64 / 24.);
        cr.set_line_width(1.9);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        match page {
            Page::Home => {
                cr.move_to(3., 10.);
                for (x, y) in [
                    (12., 3.),
                    (21., 10.),
                    (21., 21.),
                    (15., 21.),
                    (15., 14.),
                    (9., 14.),
                    (9., 21.),
                    (3., 21.),
                ] {
                    cr.line_to(x, y);
                }
                cr.close_path();
            }
            Page::History => {
                cr.arc(12., 12., 9., -3.03, 2.28);
                cr.move_to(1., 7.);
                cr.line_to(3., 12.);
                cr.line_to(8., 10.);
                cr.move_to(12., 7.);
                cr.line_to(12., 13.);
                cr.line_to(16., 15.);
            }
            Page::Profiles => {
                cr.move_to(2., 5.);
                cr.line_to(10., 5.);
                cr.line_to(12., 8.);
                cr.line_to(22., 8.);
                cr.line_to(22., 20.);
                cr.line_to(2., 20.);
                cr.close_path();
                cr.move_to(3., 11.);
                cr.line_to(21., 11.);
            }
        }
        let _ = cr.stroke();
    });
    icon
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
    compact: &adw::Breakpoint,
    request: &Rc<Cell<Option<Request>>>,
    back: &gtk::Button,
) -> [gtk::ToggleButton; 3] {
    let bar = gtk::Box::new(Orientation::Horizontal, 4);
    bar.set_halign(gtk::Align::Center);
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
        let content = gtk::Box::new(Orientation::Horizontal, 6);
        compact.add_setter(
            &content,
            "orientation",
            Some(&Orientation::Vertical.to_value()),
        );
        compact.add_setter(&content, "spacing", Some(&2.to_value()));
        content.set_halign(gtk::Align::Center);
        content.set_valign(gtk::Align::Center);
        let symbolic = gtk::Image::from_icon_name(icon);
        let outline = tab_icon(page);
        content.append(&symbolic);
        content.append(&outline);
        let text = label();
        text.set_text(title);
        text.add_css_class("heading");
        text.set_xalign(0.5);
        text.set_justify(gtk::Justification::Center);
        content.append(&text);
        let button = gtk::ToggleButton::builder()
            .child(&content)
            .hexpand(true)
            .build();
        button.add_css_class("flat");
        compact.add_setter(
            &button,
            "css-classes",
            Some(&glib::StrV::from(["flat", "vs-compact"]).to_value()),
        );
        let standard = text.natural_wrap_mode();
        follow_layout(root, &button, move |light, narrow| {
            symbolic.set_visible(!light);
            outline.set_visible(light);
            // Leave room to cross the breakpoint with enlarged fonts.
            text.set_wrap_mode(if light && !narrow {
                gtk::pango::WrapMode::WordChar
            } else {
                gtk::pango::WrapMode::Word
            });
            text.set_natural_wrap_mode(if light {
                gtk::NaturalWrapMode::None
            } else {
                standard
            });
        });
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
    let navigation = gtk::Box::new(Orientation::Vertical, 0);
    navigation.add_css_class("vs-navbar");
    // Watch the width on the divider. The labels determine the bar's
    // natural height, including wrapped words and large system fonts.
    let responsive = adw::BreakpointBin::builder()
        .width_request(280)
        .height_request(1)
        .child(&gtk::Separator::new(Orientation::Horizontal))
        .build();
    responsive.add_breakpoint(compact.clone());
    navigation.append(&bar);
    root.add_bottom_bar(&responsive);
    root.add_bottom_bar(&navigation);

    let pending = request.clone();
    back.connect_clicked(move |_| pending.set(Some(Request::Global(Page::Home))));
    tabs
}

pub struct Panel {
    pub root: adw::ToolbarView,
    pub save: Save,
    lang: Lang,
    demo: bool,
    subtitle: Label,
    header: adw::HeaderBar,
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

impl Panel {
    pub fn new(lang: Lang, send: SendCommand) -> Self {
        let root = adw::ToolbarView::new();
        panel_style(&root);
        let condition = |panel: &adw::ToolbarView| {
            adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                if panel.has_css_class("vs-light") {
                    560.
                } else {
                    460.
                },
                adw::LengthUnit::Sp,
            )
        };
        let compact = adw::Breakpoint::new(condition(&root));
        let breakpoint = compact.clone();
        root.connect_css_classes_notify(move |panel| {
            breakpoint.set_condition(Some(&condition(panel)));
        });
        let header = adw::HeaderBar::new();
        header.add_css_class("vs-top");
        header.set_show_title(false);
        let identity = gtk::Box::new(Orientation::Vertical, 0);
        identity.set_valign(gtk::Align::Center);
        let title = label();
        title.set_valign(gtk::Align::Center);
        title.set_text("Volume Scout");
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        title.add_css_class("title");
        identity.append(&title);
        let subtitle = label();
        subtitle.set_valign(gtk::Align::Center);
        subtitle.set_text(lang.loading());
        subtitle.set_accessible_role(gtk::AccessibleRole::Status);
        subtitle.add_css_class("subtitle");
        let status = subtitle.clone();
        let standard = status.natural_wrap_mode();
        identity.append(&subtitle);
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
        back.add_css_class("vs-header-action");
        header.pack_start(&back);
        let brand = gtk::Box::new(Orientation::Horizontal, 9);
        brand.set_margin_start(6);
        let logo = logo(&root);
        compact.add_setter(&logo, "visible", Some(&false.to_value()));
        compact.add_setter(&brand, "margin-start", Some(&0.to_value()));
        compact.add_setter(
            &header,
            "css-classes",
            Some(&glib::StrV::from(["vs-top", "vs-compact"]).to_value()),
        );
        brand.append(&logo);
        brand.append(&identity);
        follow_layout(&root, &header, move |light, narrow| {
            let inline = light && !narrow;
            identity.set_orientation(if inline {
                Orientation::Horizontal
            } else {
                Orientation::Vertical
            });
            status.set_natural_wrap_mode(if inline {
                gtk::NaturalWrapMode::None
            } else {
                standard
            });
            logo.queue_draw();
        });
        header.pack_start(&brand);
        let tabs = navigation(lang, &root, &compact, &request, &back);

        let notices = Notices::new();
        let content = gtk::Box::new(Orientation::Vertical, 0);
        content.append(&notices.root);
        content.append(&pages);
        root.set_content(Some(&content));
        Self {
            root,
            save,
            lang,
            subtitle,
            header,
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

    pub fn add_demo_menu(&self, menu: &gtk::MenuButton) {
        self.header.pack_end(menu);
    }

    pub fn set_demo(&mut self) {
        self.demo = true;
        self.changed.set(true);
    }

    pub fn failed(&self, error: StartError) {
        self.subtitle.set_text("");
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
            && self.subtitle.text() != self.lang.saving()
        {
            self.subtitle.set_text(self.lang.saving());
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
                self.back.set_visible(true);
                self.back.grab_focus();
            }
        }
        let lang = self.lang;
        if !self.save.pending() {
            let status = match update.status {
                ConnectionStatus::Ready if self.demo => {
                    lang.tr("Fictional data", "Données fictives")
                }
                _ if self.demo => lang.tr("Demo offline", "Démo hors ligne"),
                ConnectionStatus::MissingSocket | ConnectionStatus::Offline => lang.tr(
                    "Offline · Activity unknown",
                    "Hors ligne · Activité inconnue",
                ),
                ConnectionStatus::Discovering => {
                    lang.tr("Finding playbacks…", "Recherche de lectures…")
                }
                ConnectionStatus::Ready => lang.status(update.status),
            };
            self.subtitle.set_text(status);
            self.subtitle.set_tooltip_text(Some(if self.demo {
                status
            } else {
                lang.status(update.status)
            }));
        }
        let profile = update
            .profile_diagnostic
            .map(|d| lang.profile_message(d))
            .unwrap_or_default();
        let blocking = !matches!(update.profile_diagnostic, Some(ProfileDiagnostic::Line(_, problem)) if problem.is_warning());
        self.notices
            .show(&lang.warnings(update), &profile, blocking);
        match self.page {
            Page::Home => self.home.update(lang, update),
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
