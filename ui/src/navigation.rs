//! Keep the same controls as the header and page switcher reflow.
use crate::{
    APP_ID, Intent, Ui,
    common::{accessible_label, breakpoint, condition, label, natural},
    window::Page,
};
use adw::prelude::*;
use gtk::{
    Orientation::{Horizontal, Vertical},
    cairo, gdk, pango,
};
use std::rc::Rc;

const COMPACT_SP: i32 = 560;
const MIN_WIDTH: i32 = 280;
const GAP: i32 = 6;
const INSET: i32 = 11;

pub(crate) struct Navigation {
    pub header: adw::HeaderBar,
    pub subtitle: gtk::Label,
    pub back: gtk::Button,
    pub tabs: [gtk::ToggleButton; 3],
}

impl Navigation {
    pub fn new(window: &adw::ApplicationWindow, root: &adw::ToolbarView, ui: &Ui) -> Self {
        let compact = breakpoint(COMPACT_SP);
        let header = adw::HeaderBar::builder()
            .show_title(false)
            .css_classes(["vs-top"])
            .build();
        root.add_top_bar(&header);
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .visible(false)
            .tooltip_text(ui.tr.tr("Back to Home"))
            .build();
        back.add_css_class("vs-header-action");
        let target = ui.clone();
        back.connect_clicked(move |_| {
            target.send(Intent::Home);
        });
        header.pack_start(&back);
        let brand = gtk::Box::new(Horizontal, 9);
        brand.set_margin_start(6);
        let logo = gtk::Image::builder()
            .icon_name(APP_ID)
            .pixel_size(24)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .valign(gtk::Align::Center)
            .build();
        brand.append(&logo);
        let identity = gtk::Box::new(Horizontal, 0);
        identity.set_valign(gtk::Align::Center);
        let title = label("Volume Scout");
        title.set_valign(gtk::Align::Center);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        title.add_css_class("title");
        identity.append(&title);
        let subtitle = label(ui.tr.tr("Loading preferences and history…"));
        subtitle.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
        subtitle.set_valign(gtk::Align::Center);
        subtitle.set_accessible_role(gtk::AccessibleRole::Status);
        subtitle.add_css_class("subtitle");
        identity.append(&subtitle);
        brand.append(&identity);
        header.pack_start(&brand);
        compact.add_setter(&logo, "visible", Some(&false.to_value()));
        compact.add_setter(&brand, "margin-start", Some(&0.to_value()));
        compact.add_setter(
            &header,
            "css-classes",
            Some(&["vs-top", "vs-compact"].as_slice().to_value()),
        );
        compact.add_setter(&identity, "orientation", Some(&Vertical.to_value()));

        let bar = gtk::Box::new(Horizontal, 4);
        bar.set_halign(gtk::Align::Center);
        let entries = [
            (Page::Home, ui.tr.tr("Home")),
            (Page::History, ui.tr.tr("History")),
            (Page::Profiles, ui.tr.tr("Saved settings")),
        ];
        let tabs = entries.map(|(page, title)| {
            let tab = tab(&compact, ui, page, title);
            bar.append(&tab);
            tab
        });
        tabs[1].set_group(Some(&tabs[0]));
        tabs[2].set_group(Some(&tabs[0]));
        tabs[0].set_active(true);
        let nav = gtk::Box::new(Vertical, 0);
        nav.add_css_class("vs-navbar");
        nav.append(&bar);
        // The divider measures width only. The navigation below it can grow vertically.
        let divider = adw::BreakpointBin::builder()
            .width_request(MIN_WIDTH)
            .height_request(1)
            .child(&gtk::Separator::new(Horizontal))
            .build();
        let fit = {
            let tabs = tabs.clone();
            let compact = compact.clone();
            let divider = divider.downgrade();
            Rc::new(move |nav: &gtk::Box| {
                // Reconstruct the expanded width even when icons are above the labels.
                let mut width = natural(nav);
                for button in &tabs {
                    let content = button.child().unwrap();
                    width += natural(&content.first_child().unwrap())
                        + natural(&content.last_child().unwrap())
                        + GAP
                        + 2 * INSET
                        - natural(&content);
                }
                let measured = adw::BreakpointCondition::new_length(
                    adw::BreakpointConditionLengthType::MaxWidth,
                    width.into(),
                    adw::LengthUnit::Px,
                );
                compact.set_condition(Some(&adw::BreakpointCondition::new_or(
                    condition(COMPACT_SP),
                    measured,
                )));
                if let Some(divider) = divider.upgrade() {
                    wrap_words(nav, &tabs, divider.current_breakpoint().is_some());
                }
            })
        };
        for prop in ["gtk-font-name", "gtk-xft-dpi"] {
            let fit = fit.clone();
            let weak = nav.downgrade();
            nav.settings()
                .connect_notify_local(Some(prop), move |_, _| {
                    if let Some(nav) = weak.upgrade() {
                        fit(&nav);
                    }
                });
        }
        nav.connect_map(move |nav| fit(nav));
        let buttons = tabs.clone();
        let weak = nav.downgrade();
        divider.connect_current_breakpoint_notify(move |bin| {
            if let Some(nav) = weak.upgrade() {
                wrap_words(&nav, &buttons, bin.current_breakpoint().is_some());
            }
        });
        divider.add_breakpoint(compact);
        root.add_bottom_bar(&divider);
        root.add_bottom_bar(&nav);

        // Bubble so entries and the history list can consume their own keys first.
        let keys = gtk::EventControllerKey::new();
        let target = ui.clone();
        keys.connect_key_pressed(move |_, key, _, mods| navigate_key(&target, key, mods).into());
        window.add_controller(keys);
        Self {
            header,
            subtitle,
            back,
            tabs,
        }
    }
}

pub(crate) fn navigate_key(ui: &Ui, key: gdk::Key, mods: gdk::ModifierType) -> bool {
    let Some(panel) = ui.panel.upgrade() else {
        return false;
    };
    if panel.dialogs.opened() {
        return false;
    }
    let mask = mods & gtk::accelerator_get_default_mod_mask();
    let intent = match (mask, key) {
        (gdk::ModifierType::CONTROL_MASK, gdk::Key::_1) => Intent::Home,
        (gdk::ModifierType::CONTROL_MASK, gdk::Key::_2) => Intent::History,
        (gdk::ModifierType::CONTROL_MASK, gdk::Key::_3) => Intent::Profiles,
        (gdk::ModifierType::ALT_MASK, gdk::Key::Left) if panel.nav.back.is_visible() => {
            Intent::Home
        }
        _ => return false,
    };
    ui.send(intent)
}

fn wrap_words(nav: &gtk::Box, tabs: &[gtk::ToggleButton; 3], stacked: bool) {
    let mut labels = tabs
        .iter()
        .map(|tab| {
            tab.child()
                .unwrap()
                .last_child()
                .unwrap()
                .downcast::<gtk::Label>()
                .unwrap()
        })
        .collect::<Vec<_>>();
    let minimum = |widget: &gtk::Widget| widget.measure(Horizontal, -1).0;
    for text in &labels {
        text.set_wrap_mode(if stacked {
            pango::WrapMode::Word
        } else {
            pango::WrapMode::WordChar
        });
    }
    while stacked && minimum(nav.as_ref()) > MIN_WIDTH && !labels.is_empty() {
        let index = labels
            .iter()
            .enumerate()
            .max_by_key(|(_, text)| minimum(text.as_ref()))
            .unwrap()
            .0;
        labels
            .remove(index)
            .set_wrap_mode(pango::WrapMode::WordChar);
    }
}

fn tab(bp: &adw::Breakpoint, ui: &Ui, page: Page, title: &str) -> gtk::ToggleButton {
    let content = gtk::Box::builder()
        .spacing(GAP)
        .margin_start(INSET)
        .margin_end(INSET)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    for (prop, value) in [
        ("margin-start", 0.to_value()),
        ("margin-end", 0.to_value()),
        ("orientation", Vertical.to_value()),
        ("spacing", 2.to_value()),
        ("valign", gtk::Align::Start.to_value()),
    ] {
        bp.add_setter(&content, prop, Some(&value));
    }
    content.append(&icon(page));
    let text = label(title);
    text.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
    text.add_css_class("heading");
    text.set_xalign(0.5);
    text.set_justify(gtk::Justification::Center);
    content.append(&text);
    let button = gtk::ToggleButton::builder()
        .child(&content)
        .hexpand(true)
        .css_classes(["flat"])
        .build();
    accessible_label(&button, title);
    let ui = ui.clone();
    // Clicking an already active tab leaves its application-specific view.
    button.connect_clicked(move |_| {
        ui.send(match page {
            Page::Home => Intent::Home,
            Page::History => Intent::History,
            Page::Profiles => Intent::Profiles,
        });
    });
    button
}

fn icon(page: Page) -> gtk::DrawingArea {
    let icon = gtk::DrawingArea::builder()
        .content_width(18)
        .content_height(18)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    icon.set_draw_func(move |area, cr, width, height| {
        cr.set_source_color(&area.color());
        cr.scale(f64::from(width) / 24.0, f64::from(height) / 24.0);
        cr.set_line_width(1.9);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        let path = |points: &[(i32, i32)]| {
            cr.move_to(points[0].0.into(), points[0].1.into());
            for &(x, y) in &points[1..] {
                cr.line_to(x.into(), y.into());
            }
        };
        match page {
            Page::Home => {
                path(&[
                    (3, 10),
                    (12, 3),
                    (21, 10),
                    (21, 21),
                    (15, 21),
                    (15, 14),
                    (9, 14),
                    (9, 21),
                    (3, 21),
                ]);
                cr.close_path();
            }
            Page::History => {
                cr.arc(12.0, 12.0, 9.0, -3.03, 2.28);
                path(&[(1, 7), (3, 12), (8, 10)]);
                path(&[(12, 7), (12, 13), (16, 15)]);
            }
            Page::Profiles => {
                path(&[(2, 5), (10, 5), (12, 8), (22, 8), (22, 20), (2, 20)]);
                cr.close_path();
                path(&[(3, 11), (21, 11)]);
            }
        }
        let _ = cr.stroke();
    });
    icon
}
