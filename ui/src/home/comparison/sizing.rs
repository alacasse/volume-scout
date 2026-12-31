//! Measure the scroller's available space, not an overflowing row's
//! allocation. Reparent only on a transition between the two layouts.
use super::{Comparison, FIELDS, GAP, H, Reading, V, move_to};
use crate::{
    common::{accessible_label, natural, restore_focus, selection_bounds, text_width},
    home::{model::allocate, reading::mute_state},
};
use gtk::prelude::*;
use std::rc::Rc;

impl Drop for Comparison {
    fn drop(&mut self) {
        self.disconnect();
    }
}

impl Comparison {
    fn page(&self) -> Option<gtk::Adjustment> {
        self.header
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .map(|s| s.hadjustment())
    }

    pub(super) fn observe(self: &Rc<Self>) {
        let Some(page) = self.page() else { return };
        self.watch(&page, "page-size");
        // GtkLabel has no selection-bounds notification. Recheck a deferred
        // layout when the primary selection changes, without reading its data.
        let primary = self.header.primary_clipboard();
        let weak = Rc::downgrade(self);
        let handle = primary.connect_changed(move |_| {
            if let Some(c) = weak.upgrade()
                && c.pending_levels.get()
            {
                c.queue_resize();
            }
        });
        self.listeners
            .borrow_mut()
            .push((primary.upcast::<glib::Object>().downgrade(), handle));
        self.watch(&self.viewport.hadjustment(), "page-size");
        if let Some(view) = self.header.ancestor(adw::ToolbarView::static_type()) {
            self.watch(&view, "css-classes");
        }
        let settings = self.header.settings();
        for key in ["gtk-font-name", "gtk-xft-dpi", "gtk-overlay-scrolling"] {
            self.watch(&settings, key);
        }
        self.queue_resize();
    }

    fn watch(self: &Rc<Self>, obj: &impl IsA<glib::Object>, property: &str) {
        let weak = Rc::downgrade(self);
        let obj = obj.as_ref();
        let handle = obj.connect_notify_local(Some(property), move |_, _| {
            if let Some(c) = weak.upgrade() {
                c.queue_resize();
            }
        });
        self.listeners.borrow_mut().push((obj.downgrade(), handle));
    }

    pub(super) fn disconnect(&self) {
        for (obj, handler) in self.listeners.take() {
            if let Some(obj) = obj.upgrade() {
                obj.disconnect(handler);
            }
        }
    }

    pub(super) fn queue_resize(self: &Rc<Self>) {
        if self.queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(c) = weak.upgrade() {
                c.queued.set(false);
                c.resize();
            }
        });
    }

    fn resize(&self) {
        if !self.header.is_mapped() {
            return;
        }
        let Some(page) = self.page() else { return };
        let stacked = page.page_size() < f64::from(4 * text_width(&self.header, "0123456789"));
        self.header.set_orientation(if stacked { V } else { H });
        if !self.parent.is_mapped() || self.parent.width() <= 0 {
            return;
        }
        if let Some(identifier) = self.legend.first_child().and_downcast::<gtk::Label>() {
            let name = self.headings.titles[0];
            identifier.set_text(if stacked { "#" } else { name });
            accessible_label(&identifier, name);
        }
        let wide = self.size_columns();
        if self.wide.replace(wide) == wide {
            return;
        }
        let Some(root) = self.parent.root() else {
            return;
        };
        let focus = root
            .focus()
            .filter(|f| f.is_ancestor(&self.parent) || f.is_ancestor(&self.modes));
        let selection = focus.as_ref().and_then(selection_bounds);
        if focus.is_some() {
            root.set_focus(gtk::Widget::NONE);
        }
        if wide {
            move_to(&self.modes, &self.header);
            self.header
                .reorder_child_after(&self.modes, Some(&self.contents));
        } else {
            move_to(&self.modes, &self.parent);
            self.parent
                .reorder_child_after(&self.modes, self.differences.parent().as_ref());
        }
        self.modes.set_margin_bottom(if wide { 0 } else { 5 });
        self.modes.set_valign(gtk::Align::Center);
        self.modes.set_margin_end(if wide { 10 } else { 0 });
        self.controls
            .options
            .set_orientation(if wide { H } else { V });
        self.render();
        if let Some(target) = focus {
            if target.is_mapped() {
                restore_focus(&target, selection);
            } else if !wide && target.is_ancestor(&self.headings.root) {
                restore_focus(&self.controls.sort, None);
            } else if wide && target.is_ancestor(&self.controls.sort_line) {
                if let Some(button) = self
                    .headings
                    .buttons
                    .get(self.controls.sort.selected() as usize)
                {
                    restore_focus(button, None);
                }
            } else if target == self.top {
                restore_focus(&self.compare, None);
            }
        }
    }

    pub(super) fn size_columns(&self) -> bool {
        if !self.parent.is_mapped() {
            return false;
        }
        let Some(page) = self.page() else {
            return false;
        };
        let width = self.parent.width() - (page.upper() - page.page_size()).max(0.) as i32;
        if width <= 0 {
            return false;
        }
        let rows = self.rows.borrow();
        let Some(sample) = rows.values().next() else {
            return false;
        };
        let tr = self.ui.tr;
        let comparing = self.compare.is_active();
        let pin = rows
            .values()
            .filter_map(|r| r.matrix.journal.as_ref())
            .find(|b| b.get_visible())
            .map_or(0, natural);
        let status = [
            tr.tr("Reference"),
            tr.tr("Identical"),
            tr.tr("Different"),
            tr.tr("Check"),
        ]
        .into_iter()
        .map(|text| text_width(&sample.matrix.status, text))
        .max()
        .unwrap();
        let first = &self.headings.buttons[0];
        first.set_width_request(pin + sample.matrix.header.spacing() + status);
        self.headings.spacer.set_width_request(2 * pin + 5);
        let bar = if comparing && self.wide.get() {
            (self.viewport.width() - self.viewport.hadjustment().page_size() as i32).max(0)
        } else {
            0
        };
        let mut pending = false;
        for row in rows.values() {
            pending |= row.fit_channels(width - bar);
        }
        self.pending_levels.set(pending);
        self.headings.root.set_margin_end(bar);
        self.pinned.set_margin_end(bar);
        let space = width
            - bar
            - first.measure(H, -1).0
            - self.headings.spacer.measure(H, -1).0
            - GAP * (FIELDS as i32 + 1);
        let minimum = self.minimum(sample);
        // A non-overlay scrollbar can itself cause another reflow.
        let reserve = if comparing
            && rows.len() > 6
            && (!self.viewport.is_overlay_scrolling()
                || !self.viewport.settings().is_gtk_overlay_scrolling())
        {
            self.viewport.vscrollbar().measure(H, -1).0
        } else {
            0
        };
        if space - (reserve - bar).max(0) < minimum.iter().sum::<i32>() {
            return false;
        }
        if comparing {
            let mut wanted = minimum;
            for row in rows.values().filter(|r| r.tile.get_visible()) {
                for (i, field) in row.matrix.fields.iter().enumerate() {
                    wanted[i] = wanted[i].max(text_width(&field.value, &field.value.text()));
                }
                let count = &row.matrix.count;
                wanted[FIELDS - 1] = wanted[FIELDS - 1].max(text_width(count, &count.text()));
            }
            wanted[3] = wanted[3].max(wanted[4]);
            wanted[4] = wanted[3];
            for (i, width) in allocate(minimum, wanted, space).into_iter().enumerate() {
                self.headings.buttons[i + 1].set_width_request(width);
                if self.wide.get() {
                    for row in rows.values().filter(|r| r.tile.get_visible()) {
                        row.matrix.fields[i].cell.set_width_request(width);
                    }
                }
            }
        } else if self.wide.get() {
            let state = [None, Some(true), Some(false)]
                .into_iter()
                .map(|m| text_width(&sample.state, mute_state(&self.ui, m).1))
                .max()
                .unwrap()
                + GAP;
            let col = &self.columns;
            let fixed = state
                + self.legend.spacing() * 7
                + [
                    &col.id,
                    &col.scale,
                    &col.gain,
                    &col.ceiling,
                    &col.mute,
                    &col.details,
                ]
                .into_iter()
                .map(|g| {
                    g.widgets()
                        .iter()
                        .find(|w| w.get_visible())
                        .map_or(0, natural)
                })
                .sum::<i32>();
            let available = (width - fixed).max(0);
            for row in rows.values() {
                row.state.set_width_request(state);
                let text = text_width(&row.destination, &row.destination.text()) + GAP;
                row.destination.set_width_request(text.min(available));
            }
        }
        true
    }

    fn minimum(&self, sample: &Reading) -> [i32; FIELDS] {
        let tr = self.ui.tr;
        let unknown = tr.ctx("channel side", "Unknown");
        let factor = tr.tr("unknown");
        let mute = [tr.ctx("mute", "Unknown"), tr.ctx("mute", "Off")]
            .into_iter()
            .max_by_key(|text| text_width(&sample.matrix.fields[2].value, text))
            .unwrap();
        let short = [
            factor,
            factor,
            mute,
            unknown,
            unknown,
            tr.ctx("levels", "Unknown"),
            tr.ctx("positions", "Unknown"),
            tr.tr("Destination"),
        ];
        let mut widths = std::array::from_fn(|i| {
            let heading = format!("{} ↑", self.headings.titles[i + 1]);
            (text_width(&self.headings.labels[i + 1], &heading) + 2)
                .max(text_width(&sample.matrix.fields[i].value, short[i]) + 3)
        });
        widths[3] = widths[3].max(widths[4]);
        widths[4] = widths[3];
        widths
    }
}
