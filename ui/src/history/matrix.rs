//! Measure all fields together. Only move grid cells when the available
//! width changes, so selectable values retain their focus and selection.
use super::{
    H, V,
    inspector::{centered, container, text},
};
use crate::{
    common::{natural, text_width},
    i18n::Lang,
};
use gtk::prelude::*;
use std::{cell::Cell, rc::Rc};

pub(super) fn drawing(classes: &[&str]) -> gtk::DrawingArea {
    gtk::DrawingArea::builder()
        .accessible_role(gtk::AccessibleRole::Presentation)
        .css_classes(classes)
        .build()
}

pub(super) fn responsive(content: &gtk::Box, arrange: impl Fn(i32) + 'static) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(content));
    let probe = drawing(&[]);
    probe.set_can_target(false);
    overlay.add_overlay(&probe);
    let pending = Rc::new(Cell::new(false));
    let arrange = Rc::new(arrange);
    let schedule = move |area: &gtk::DrawingArea| {
        if pending.replace(true) {
            return;
        }
        let (probe, arrange, pending) = (area.downgrade(), arrange.clone(), pending.clone());
        glib::idle_add_local_once(move || {
            pending.set(false);
            if let Some(area) = probe.upgrade()
                && area.is_mapped()
            {
                arrange(area.width());
            }
        });
    };
    probe.connect_map(schedule.clone());
    probe.connect_resize(move |area, _, _| schedule(area));
    overlay
}

struct Pair {
    grid: gtk::Grid,
    name: gtk::Widget,
    values: [gtk::Widget; 2],
    arrow: gtk::Widget,
    captions: Vec<gtk::Label>,
}
struct Shared {
    grid: gtk::Grid,
    name: gtk::Widget,
    value: gtk::Widget,
    pads: [gtk::Box; 2],
}
pub(super) struct Matrix {
    tr: Lang,
    body: gtk::Box,
    pairs: Vec<Pair>,
    shared: Vec<Shared>,
    singles: Vec<(gtk::Box, gtk::Widget, gtk::Widget)>,
    pub headers: [gtk::Label; 2],
}

fn grid() -> gtk::Grid {
    gtk::Grid::builder()
        .column_homogeneous(true)
        .css_classes(["vs-h-rule"])
        .build()
}
fn cell(grid: &gtk::Grid, widget: &impl IsA<gtk::Widget>) -> gtk::GridLayoutChild {
    grid.layout_manager()
        .unwrap()
        .layout_child(widget)
        .downcast()
        .unwrap()
}
fn place(grid: &gtk::Grid, widget: &impl IsA<gtk::Widget>, column: i32, row: i32, span: i32) {
    let cell = cell(grid, widget);
    cell.set_column(column);
    cell.set_row(row);
    cell.set_column_span(span);
}

impl Matrix {
    pub fn new(tr: Lang, title: Option<&str>) -> Self {
        let mut matrix = Self {
            tr,
            body: container(V, 0, &["vs-h-matrix"]),
            pairs: vec![],
            shared: vec![],
            singles: vec![],
            headers: [
                centered(tr.tr("Before"), &[]),
                centered(tr.tr("After"), &[]),
            ],
        };
        if let Some(title) = title {
            let [left, right] = matrix.headers.clone();
            matrix.add_pair(&text(title, &[]), &left, &right, false, true);
        }
        matrix
    }
    pub fn append(&self, widget: &impl IsA<gtk::Widget>) {
        self.body.append(widget);
    }
    pub fn finish(self, body: &gtk::Box) {
        let grid = self.body.clone();
        body.append(&responsive(&grid, move |width| self.arrange(width - 14)));
    }

    pub fn pair(
        &mut self,
        name: &impl IsA<gtk::Widget>,
        left: &impl IsA<gtk::Widget>,
        right: &impl IsA<gtk::Widget>,
        changed: bool,
    ) {
        self.add_pair(name, left, right, changed, false);
    }
    fn add_pair(
        &mut self,
        name: &impl IsA<gtk::Widget>,
        left: &impl IsA<gtk::Widget>,
        right: &impl IsA<gtk::Widget>,
        changed: bool,
        header: bool,
    ) {
        let grid = grid();
        let arrow: gtk::Widget = if changed {
            grid.add_css_class("vs-h-change");
            // Keep decorative arrows out of the grid's minimum width.
            let slot = gtk::Overlay::new();
            slot.set_can_target(false);
            slot.set_child(Some(&gtk::Box::new(H, 0)));
            let arrow = gtk::Image::from_icon_name("go-next-symbolic");
            arrow.add_css_class("vs-h-arrow");
            slot.add_overlay(&arrow);
            slot.upcast()
        } else {
            gtk::Box::new(H, 0).upcast()
        };
        if header {
            grid.add_css_class("vs-h-stripe");
        }
        grid.attach(name, 0, 0, 6, 1);
        let mut captions = vec![];
        let values = [left.as_ref().clone(), right.as_ref().clone()];
        for (i, value) in values.iter().enumerate() {
            if !header {
                let caption = text(
                    if i == 0 {
                        self.tr.tr("Before")
                    } else {
                        self.tr.tr("After")
                    },
                    &["vs-muted", "caption"],
                );
                caption.set_visible(false);
                grid.attach(&caption, 0, i as i32 + 1, 6, 1);
                captions.push(caption);
            }
            grid.attach(value, 6 + 8 * i as i32, 0, 6, 1);
            if i == 0 {
                grid.attach(&arrow, 12, 0, 2, 1);
            }
        }
        self.append(&grid);
        self.pairs.push(Pair {
            grid,
            name: name.as_ref().clone(),
            values,
            arrow,
            captions,
        });
    }

    pub fn shared_level(&mut self, name: &gtk::Box, value: &gtk::Box) {
        let grid = grid();
        let pads = [gtk::Box::new(H, 0), gtk::Box::new(H, 0)];
        grid.attach(name, 0, 0, 6, 1);
        grid.attach(&pads[0], 6, 0, 4, 1);
        grid.attach(value, 10, 0, 6, 1);
        grid.attach(&pads[1], 16, 0, 4, 1);
        self.append(&grid);
        self.shared.push(Shared {
            grid,
            name: name.clone().upcast(),
            value: value.clone().upcast(),
            pads,
        });
    }

    pub fn single(
        &mut self,
        name: &impl IsA<gtk::Widget>,
        value: &impl IsA<gtk::Widget>,
        muted: bool,
    ) {
        let line = container(H, 8, &["vs-h-rule"]);
        if muted {
            line.add_css_class("vs-h-muted");
        }
        name.set_hexpand(true);
        line.append(name);
        value.set_halign(gtk::Align::End);
        line.append(value);
        self.append(&line);
        self.singles
            .push((line, name.as_ref().clone(), value.as_ref().clone()));
    }

    fn arrange(&self, width: i32) {
        for (line, name, value) in &self.singles {
            let fits = natural(name) + natural(value) + line.spacing() <= width;
            line.set_orientation(if fits { H } else { V });
            value.set_halign(if fits {
                gtk::Align::End
            } else {
                gtk::Align::Start
            });
        }
        if self.pairs.is_empty() {
            return;
        }
        let field = self
            .pairs
            .iter()
            .map(|p| natural(&p.name))
            .chain(self.shared.iter().map(|s| natural(&s.name)))
            .max()
            .unwrap_or(0)
            + 6;
        // Invisible column headers still participate in the decision to unstack.
        let values = self
            .pairs
            .iter()
            .flat_map(|p| {
                p.values.iter().enumerate().map(|(i, value)| {
                    if p.captions.is_empty() {
                        text_width(value, &self.headers[i].text())
                    } else {
                        natural(value)
                    }
                })
            })
            .chain(self.shared.iter().map(|s| natural(&s.value)))
            .max()
            .unwrap_or(0)
            + 6;
        let unit = width / 20;
        let (field, span) = if field.max(values) <= unit * 6 {
            (6, 6)
        } else if field <= unit * 5 && values <= unit * 7 && unit >= 16 {
            (5, 7)
        } else {
            (20, 14)
        };
        let stacked = field == 20;
        for s in &self.shared {
            let name = cell(&s.grid, &s.name);
            if name.column_span() == field {
                continue;
            }
            name.set_column_span(field);
            let pad = (20 - field - span) / 2;
            for (widget, column) in s.pads.iter().zip([field, 20 - pad]) {
                widget.set_visible(!stacked);
                if !stacked {
                    place(&s.grid, widget, column, 0, pad);
                }
            }
            place(
                &s.grid,
                &s.value,
                if stacked { 6 } else { field + pad },
                i32::from(stacked),
                span,
            );
            s.grid.set_row_spacing(if stacked { 5 } else { 0 });
        }
        for p in &self.pairs {
            let name = cell(&p.grid, &p.name);
            if name.column_span() == field {
                continue;
            }
            name.set_column_span(field);
            p.arrow.set_visible(!stacked);
            if !stacked {
                place(&p.grid, &p.arrow, field + span, 0, 20 - field - 2 * span);
            }
            p.grid.set_row_spacing(if stacked { 5 } else { 0 });
            for caption in &p.captions {
                caption.set_visible(stacked);
            }
            for (i, value) in p.values.iter().enumerate() {
                if p.captions.is_empty() {
                    value.set_visible(!stacked);
                }
                let (col, row) = if stacked {
                    (6, i as i32 + 1)
                } else {
                    (if i == 0 { field } else { 20 - span }, 0)
                };
                place(&p.grid, value, col, row, span);
            }
        }
    }
}
