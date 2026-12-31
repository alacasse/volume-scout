//! Each application keeps its disclosures and comparison while filtered.
//! The two global lists share cards, but own independent scroll positions.
mod cards;
mod comparison;
mod matrix;
mod model;
mod reading;
mod sources;
#[cfg(test)]
mod tests;
mod widgets;

use crate::{
    Ui,
    common::{Notice, breakpoint, label, preserve_focus, scale_description, scale_help},
    wire,
};
use adw::prelude::*;
use cards::Cards;
use comparison::Comparison;
use gtk::Orientation::{Horizontal as H, Vertical as V};
use matrix::Matrix;
use model::matches;
use std::{cell::RefCell, rc::Rc};
use widgets::*;

pub(crate) struct Home {
    ui: Ui,
    root: adw::BreakpointBin,
    main: gtk::ToggleButton,
    all: gtk::ToggleButton,
    search: gtk::SearchEntry,
    inventory: Notice,
    scale: gtk::Label,
    cards: RefCell<Cards>,
    scroll: gtk::ScrolledWindow,
    main_position: gtk::Adjustment,
    all_position: gtk::Adjustment,
}

impl Home {
    pub(crate) fn new(ui: Ui) -> Self {
        let tr = ui.tr;
        let page = gtk::Box::new(V, 9);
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
        let heading = gtk::Box::new(H, 2);
        let title = gtk::Label::new(Some(tr.tr("Applications")));
        title.add_css_class("vs-home-title");
        heading.append(&title);
        heading.append(&scale_help(&ui));
        let filters = gtk::Box::new(H, 0);
        filters.set_hexpand(true);
        filters.set_halign(gtk::Align::End);
        filters.add_css_class("vs-segments");
        let main = gtk::ToggleButton::with_label(tr.tr("Favorites & active"));
        main.set_widget_name("home-main");
        main.set_active(true);
        let all = gtk::ToggleButton::with_label(tr.ctx("applications", "All"));
        all.set_widget_name("home-all");
        all.set_tooltip_text(Some(tr.tr("All applications")));
        all.set_group(Some(&main));
        if let Some(label) = main.child().and_downcast::<gtk::Label>() {
            label.set_wrap(true);
            label.set_justify(gtk::Justification::Center);
        }
        for button in [&main, &all] {
            button.add_css_class("flat");
            filters.append(button);
        }
        let search = gtk::SearchEntry::builder()
            .placeholder_text(tr.tr("Application, identity or playback #11"))
            .visible(false)
            .hexpand(true)
            .build();
        search.set_widget_name("home-search");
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
        let cards = Cards::new(&ui);
        let content = gtk::Box::new(V, 10);
        content.set_margin_bottom(12);
        let scale = label(&scale_description(&ui));
        scale.add_css_class("vs-muted");
        content.append(&scale);
        content.append(&cards.root);
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .child(&content)
            .build();
        page.append(&scroll);
        let main_position = scroll.vadjustment();
        let all_position = gtk::Adjustment::default();

        // Reflow the same entry so text input and selection survive resizing.
        let grid = inputs.layout_manager().unwrap();
        let cell = grid.layout_child(&search);
        let controls = grid.layout_child(&filters);
        let rows = [
            inputs.upcast_ref::<gtk::Widget>(),
            inventory.row.upcast_ref(),
            content.upcast_ref(),
        ];
        for row in rows {
            row.set_margin_start(12);
            row.set_margin_end(12);
        }
        let short = tr.tr("Gain 0–1.5× · Mark at 1× · Separate ceiling");
        for (width, stacked) in [(680, false), (430, true)] {
            let bp = breakpoint(width);
            bp.add_setter(&controls, "column", Some(&i32::from(!stacked).to_value()));
            bp.add_setter(&controls, "row", Some(&i32::from(stacked).to_value()));
            if stacked {
                bp.add_setter(&filters, "halign", Some(&gtk::Align::Start.to_value()));
                bp.add_setter(&scale, "xalign", Some(&0.5f32.to_value()));
                bp.add_setter(
                    &scale,
                    "justify",
                    Some(&gtk::Justification::Center.to_value()),
                );
            }
            bp.add_setter(&cell, "row", Some(&(1 + i32::from(stacked)).to_value()));
            bp.add_setter(&cell, "column", Some(&0i32.to_value()));
            bp.add_setter(&cell, "column-span", Some(&2i32.to_value()));
            for row in rows {
                bp.add_setter(row, "margin-start", Some(&6i32.to_value()));
                bp.add_setter(row, "margin-end", Some(&6i32.to_value()));
            }
            bp.add_setter(&scale, "label", Some(&short.to_value()));
            root.add_breakpoint(bp);
        }
        preserve_focus(&root, &page);
        let view = ui.clone();
        all.connect_toggled(move |_| view.refresh());
        let position = all_position.clone();
        let view = ui.clone();
        search.connect_changed(move |_| {
            position.set_value(0.);
            view.refresh();
        });
        search.connect_stop_search(|entry| entry.set_text(""));
        Self {
            ui,
            root,
            main,
            all,
            search,
            inventory,
            scale,
            cards: RefCell::new(cards),
            scroll,
            main_position,
            all_position,
        }
    }

    pub(crate) fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    pub(crate) fn update(&self, frame: Rc<wire::Update>) {
        let tr = self.ui.tr;
        let message=match frame.status {
            wire::Status::Offline=>tr.tr("Connection unavailable. Application activity is unknown until the next complete inventory."),
            wire::Status::MissingSocket=>tr.tr("Cannot locate the PipeWire socket. Application activity is unknown until the next complete inventory."),
            wire::Status::Discovering=>tr.tr("Checking for playbacks. Application activity is unknown until the inventory is complete."),
            wire::Status::Ready=>"",
        };
        self.inventory.update(message, false);
        self.scale.set_visible(message.is_empty());
        let all = self.all.is_active();
        let position = if all {
            &self.all_position
        } else {
            &self.main_position
        };
        if self.scroll.vadjustment() != *position {
            self.scroll.set_vadjustment(Some(position));
            self.search.set_visible(all);
        }
        let filter = if all { &self.all } else { &self.main };
        self.cards
            .borrow_mut()
            .update(&frame, all, &self.search.text(), filter);
    }
}
