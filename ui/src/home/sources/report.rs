//! The preview follows the same application as its drawer. Opening it
//! never writes to the clipboard.
use super::wrapping;
use crate::{common::accessible_label, i18n::Lang};
use gtk::{Orientation::Vertical, gdk, prelude::*};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(super) struct Report {
    text: RefCell<String>,
    preview: glib::WeakRef<gtk::TextView>,
}

fn button(title: &str, name: &str) -> gtk::Button {
    let label = wrapping(title);
    label.set_xalign(0.5);
    let button = gtk::Button::builder().child(&label).build();
    button.set_widget_name(name);
    accessible_label(&button, title);
    button
}

impl Report {
    pub(super) fn new(tr: Lang, actions: &gtk::Box) -> Rc<Self> {
        let report = Rc::new(Self::default());
        let open = button(tr.tr("Copy report…"), "source-report");
        open.add_css_class("flat");
        let weak = Rc::downgrade(&report);
        open.connect_clicked(move |open| {
            if let Some(report) = weak.upgrade() {
                report.present(tr, open);
            }
        });
        actions.append(&open);
        report
    }

    pub(super) fn update(&self, text: &str) {
        let mut old = self.text.borrow_mut();
        if old.as_str() == text {
            return;
        }
        let text = text.replace('\0', "�");
        if let Some(view) = self.preview.upgrade() {
            let buffer = view.buffer();
            // A channel list may appear twice. Anchor it to the unchanged
            // prefix or suffix before attempting a unique match elsewhere.
            let selected = buffer.selection_bounds().and_then(|(a, b)| {
                let start = a.offset();
                let end = b.offset();
                let selection = buffer.text(&a, &b, true);
                let offset = if text
                    .starts_with(buffer.text(&buffer.start_iter(), &b, true).as_str())
                {
                    start
                } else if text.ends_with(buffer.text(&a, &buffer.end_iter(), true).as_str()) {
                    text.chars().count() as i32 - (buffer.char_count() - start)
                } else if old.matches(selection.as_str()).count() == 1
                    && text.matches(selection.as_str()).count() == 1
                {
                    text.split_once(selection.as_str())?.0.chars().count() as i32
                } else {
                    // Current and last ceilings can change on either side
                    // of two identical channel lists in the same update.
                    if text.lines().count() != old.lines().count() {
                        return None;
                    }
                    let prefix: usize = text
                        .split_inclusive('\n')
                        .take(a.line() as usize)
                        .map(str::len)
                        .sum();
                    let line = text.get(prefix..)?;
                    let column = a.line_offset() as usize;
                    let byte = line.char_indices().nth(column)?.0;
                    if line[..byte].contains('\n') || !line[byte..].starts_with(selection.as_str())
                    {
                        return None;
                    }
                    text[..prefix + byte].chars().count() as i32
                };
                let limit = offset + end - start;
                Some(if buffer.cursor_position() == start {
                    (offset, limit)
                } else {
                    (limit, offset)
                })
            });
            if let Some((cursor, bound)) = selected {
                // Releasing the primary selection, even briefly, can clear
                // its replacement when X11 delivers the loss event later.
                let mut split = buffer.start_iter();
                buffer.insert(&mut split, &text);
                buffer.select_range(
                    &buffer.iter_at_offset(cursor),
                    &buffer.iter_at_offset(bound),
                );
                buffer.delete(&mut split, &mut buffer.end_iter());
                view.scroll_mark_onscreen(&buffer.get_insert());
            } else {
                buffer.set_text(&text);
            }
        }
        *old = text;
    }

    fn present(&self, tr: Lang, open: &gtk::Button) {
        let Some(parent) = open.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let title = tr.tr("Sources report");
        let window = gtk::Window::builder()
            .title(title)
            .transient_for(&parent)
            .modal(true)
            .destroy_with_parent(true)
            .default_width(parent.width().clamp(280, 720))
            .default_height(parent.height().clamp(200, 520))
            .build();
        let body = gtk::Box::new(Vertical, 8);
        window.set_child(Some(&body));
        let view = gtk::TextView::builder()
            .editable(false)
            .accepts_tab(false)
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(14)
            .right_margin(14)
            .top_margin(12)
            .bottom_margin(12)
            .build();
        view.set_widget_name("home-report");
        accessible_label(&view, title);
        self.preview.set(Some(&view));
        let buffer = view.buffer();
        buffer.set_enable_undo(false);
        buffer.set_text(&self.text.borrow());
        buffer.place_cursor(&buffer.start_iter());
        body.append(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(&view)
                .build(),
        );
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        controls.set_margin_start(10);
        controls.set_margin_end(10);
        controls.set_margin_bottom(10);
        let back = button(tr.tr("Back to Sources"), "report-back");
        let weak = window.downgrade();
        back.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        controls.append(&back);
        let copy = button(tr.tr("Copy full report"), "report-copy");
        copy.add_css_class("suggested-action");
        copy.set_hexpand(true);
        copy.connect_clicked(move |button| {
            button.clipboard().set_text(&buffer.text(
                &buffer.start_iter(),
                &buffer.end_iter(),
                true,
            ));
        });
        controls.append(&copy);
        body.append(&controls);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = window.downgrade();
        keys.connect_key_pressed(move |_, key, _, mods| {
            if (key == gdk::Key::Escape
                || key == gdk::Key::Left && mods.contains(gdk::ModifierType::ALT_MASK))
                && let Some(window) = weak.upgrade()
            {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        let weak = open.downgrade();
        window.connect_close_request(move |_| {
            if let Some(open) = weak.upgrade() {
                open.grab_focus();
            }
            glib::Propagation::Proceed
        });
        window.present();
        view.grab_focus();
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        if let Some(window) = self
            .preview
            .upgrade()
            .and_then(|v| v.root())
            .and_downcast::<gtk::Window>()
        {
            window.close();
        }
    }
}
