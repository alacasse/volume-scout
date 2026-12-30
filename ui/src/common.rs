//! Shared presentation primitives. Measurements always use the current widget font.
use crate::Ui;
use adw::prelude::*;
use gtk::pango;
use std::cell::Cell;

pub(crate) use crate::focus::{preserve_focus, restore_focus, reveal_focus, selection_bounds};
pub(crate) use crate::gauge::{MAX_GAIN, draw_color, draw_gain};

pub(crate) fn accessible_label(widget: &impl IsA<gtk::Widget>, text: &str) {
    widget
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(&text.replace('\0', "�"))]);
}

pub(crate) fn label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text.replace('\0', "�"))
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .build()
}

pub(crate) fn natural(widget: &impl IsA<gtk::Widget>) -> i32 {
    widget.measure(gtk::Orientation::Horizontal, -1).1
}

pub(crate) fn text_width(widget: &impl IsA<gtk::Widget>, text: &str) -> i32 {
    widget
        .create_pango_layout(Some(&text.replace('\0', "�")))
        .pixel_size()
        .0
}

pub(crate) fn mute_icon_name(mute: Option<bool>) -> &'static str {
    match mute {
        Some(true) => "audio-volume-muted-symbolic",
        Some(false) => "audio-volume-high-symbolic",
        None => "dialog-question-symbolic",
    }
}

pub(crate) fn inset(widget: &impl IsA<gtk::Widget>) {
    widget.set_margin_start(16);
    widget.set_margin_end(16);
    widget.set_margin_top(12);
    widget.set_margin_bottom(16);
}

pub(crate) fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    inset(child);
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(child)
        .build()
}

pub(crate) fn scale_description(ui: &Ui) -> String {
    ui.tr
        .tr("Gain gauges run from 0 to 1.5× with a mark at 1×. The mixing ceiling is separate.")
        .into()
}

pub(crate) fn scale_help(ui: &Ui) -> gtk::MenuButton {
    let caption = label(&scale_description(ui));
    caption.set_max_width_chars(32);
    let title = ui.tr.tr("Reading gain gauges");
    let button = gtk::MenuButton::builder()
        .icon_name("help-about-symbolic")
        .has_frame(false)
        .tooltip_text(title)
        .valign(gtk::Align::Center)
        .popover(&gtk::Popover::builder().child(&caption).build())
        .build();
    accessible_label(&button, title);
    button
}

pub(crate) struct Notice {
    pub row: gtk::Box,
    icon: gtk::Image,
    pub text: gtk::Label,
}

impl Notice {
    pub fn new() -> Self {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let icon = gtk::Image::builder().valign(gtk::Align::Start).build();
        let text = label("");
        text.set_hexpand(true);
        // Leave initial focus to GTK before enabling selection for Copy.
        text.connect_map(|text| {
            if !text.is_selectable() {
                let text = text.clone();
                glib::idle_add_local_once(move || text.set_selectable(true));
            }
        });
        row.append(&icon);
        row.append(&text);
        Self { row, icon, text }
    }

    pub fn update(&self, message: &str, blocking: bool) -> bool {
        let message = message.replace('\0', "�");
        let changed = self.text.text().as_str() != message;
        if changed {
            self.text.set_text(&message);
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
        self.row.set_visible(!message.is_empty());
        changed
    }
}

pub(crate) fn condition(width: i32) -> adw::BreakpointCondition {
    adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        width.into(),
        adw::LengthUnit::Sp,
    )
}

pub(crate) fn breakpoint(width: i32) -> adw::Breakpoint {
    adw::Breakpoint::new(condition(width))
}

pub(crate) fn follow_layout(widget: &impl IsA<gtk::Widget>, callback: impl Fn(bool) + 'static) {
    let compact = Cell::new(widget.has_css_class("vs-compact"));
    callback(compact.get());
    widget.connect_css_classes_notify(move |w| {
        let next = w.has_css_class("vs-compact");
        if compact.replace(next) != next {
            callback(next);
        }
    });
}

fn redraw(widget: &gtk::Widget) {
    if widget.is::<gtk::DrawingArea>() {
        widget.queue_draw();
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        redraw(&current);
    }
}

pub(crate) fn terminal(root: &adw::ToolbarView, active: bool) {
    if active {
        root.add_css_class("vs-terminal")
    } else {
        root.remove_css_class("vs-terminal")
    }
    redraw(root.as_ref());
}

pub(crate) fn palette(root: &adw::ToolbarView, dark: bool, contrast: bool) {
    let scheme = if dark { "vs-dark" } else { "vs-light" };
    if root.has_css_class(scheme) && root.has_css_class("vs-high-contrast") == contrast {
        return;
    }
    let classes = root.css_classes();
    let mut next: Vec<_> = classes
        .iter()
        .map(|s| s.as_str())
        .filter(|s| !matches!(*s, "vs-dark" | "vs-light" | "vs-high-contrast"))
        .collect();
    next.push(scheme);
    if contrast {
        next.push("vs-high-contrast");
    }
    root.set_css_classes(&next);
    redraw(root.as_ref());
}

pub(crate) fn panel_style(root: &adw::ToolbarView) {
    root.add_css_class("vs-panel");
    let display = root.display();
    for css in [
        include_str!("common.css"),
        include_str!("home.css"),
        include_str!("history.css"),
        include_str!("profiles.css"),
    ] {
        let provider = gtk::CssProvider::new();
        provider.load_from_data(css);
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    let manager = adw::StyleManager::for_display(&display);
    palette(root, manager.is_dark(), manager.is_high_contrast());
    for property in ["dark", "high-contrast"] {
        let root = root.downgrade();
        manager.connect_notify_local(Some(property), move |manager, _| {
            if let Some(root) = root.upgrade() {
                palette(&root, manager.is_dark(), manager.is_high_contrast());
            }
        });
    }
}
