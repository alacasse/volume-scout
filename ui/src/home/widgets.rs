use crate::{
    Intent, Journal, Lookup, Ui,
    common::{accessible_label, label, selection_bounds},
    wire::{Application, OpeningId},
};
use gtk::{
    Orientation::{Horizontal as H, Vertical as V},
    pango,
    prelude::*,
};
use std::{cell::Cell, rc::Rc};

pub(super) fn wrapping(text: &str) -> gtk::Label {
    let attrs = pango::AttrList::new();
    attrs.insert(pango::AttrInt::new_insert_hyphens(false));
    let label = label(text);
    label.set_attributes(Some(&attrs));
    label.set_max_width_chars(48);
    label
}

/// Keep selected text anchored as readings change around it. GTK
/// selection offsets count Unicode characters, not bytes.
pub(super) fn show(label: &gtk::Label, text: &str) {
    let text = text.replace('\0', "�");
    let old = label.text();
    if old.as_str() != text {
        let selected = selection_bounds(label).and_then(|(a, b)| {
            // Two highlights can repeat the same fact. Match the unchanged
            // prefix or suffix before looking for a unique occurrence.
            let end = b as usize;
            if old.chars().take(end).eq(text.chars().take(end)) {
                return Some((a, b));
            }
            let tail = old.chars().count() - a as usize;
            if old
                .chars()
                .rev()
                .take(tail)
                .eq(text.chars().rev().take(tail))
            {
                let start = (text.chars().count() - tail) as i32;
                return Some((start, start + b - a));
            }
            let part: String = old
                .chars()
                .skip(a as usize)
                .take((b - a) as usize)
                .collect();
            if part.is_empty()
                || old.matches(&part).count() != 1
                || text.matches(&part).count() != 1
            {
                return None;
            }
            let start = text.split_once(&part)?.0.chars().count() as i32;
            Some((start, start + b - a))
        });
        label.set_text(&text);
        if let Some((a, b)) = selected {
            // Let GTK release the previous primary selection first. Otherwise
            // the delayed ownership change can clear its replacement on X11.
            let target = label.downgrade();
            let expected = label.text();
            glib::idle_add_local_once(move || {
                if let Some(label) = target.upgrade()
                    && label.has_focus()
                    && label.text() == expected
                    && label.selection_bounds().is_none()
                {
                    label.select_region(a, b);
                }
            });
        }
    }
    label.set_visible(!text.is_empty());
}

pub(super) fn move_to(widget: &impl IsA<gtk::Widget>, parent: &gtk::Box) {
    if let Some(previous) = widget.parent().and_downcast::<gtk::Box>() {
        previous.remove(widget);
    }
    parent.append(widget);
}

pub(super) fn journal(
    ui: &Ui,
    owner: &Application,
    opening: OpeningId,
    compact: bool,
) -> gtk::Button {
    let title = ui
        .tr
        .fmt("Journal for playback #{opening}", &[("opening", &opening)]);
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.set_tooltip_text(Some(&title));
    if compact {
        button.set_icon_name("document-open-recent-symbolic");
        button.set_widget_name("compare-journal");
    } else {
        button.set_label(&title);
        if let Some(label) = button.child().and_downcast::<gtk::Label>() {
            label.set_wrap(true);
            label.set_justify(gtk::Justification::Center);
        }
        button.set_widget_name("stream-journal");
    }
    accessible_label(&button, &title);
    let journal = Journal {
        app_id: owner.id,
        name: owner.label.clone(),
        opening: Some(opening),
    };
    let ui = ui.clone();
    button.connect_clicked(move |_| {
        ui.send(Intent::Journal(journal.clone()));
    });
    button
}

pub(super) fn lookup(
    ui: &Ui,
    owner: Option<&Application>,
    opening: Option<OpeningId>,
) -> gtk::Button {
    let caption = wrapping(ui.tr.tr("Find saved settings"));
    caption.set_xalign(0.5);
    let button = gtk::Button::builder().child(&caption).build();
    button.set_widget_name(if opening.is_some() {
        "stream-settings"
    } else {
        "source-settings"
    });
    let lookup = Lookup {
        app_id: owner.map(|o| o.id),
        opening,
    };
    let ui = ui.clone();
    button.connect_clicked(move |_| {
        ui.send(Intent::Lookup(lookup.clone()));
    });
    button
}

pub(super) fn disclosure(title: &str, content: &gtk::Box, icon: Option<&str>) -> gtk::ToggleButton {
    let face = gtk::Box::new(H, 5);
    face.set_halign(gtk::Align::Center);
    if let Some(icon) = icon {
        face.append(&gtk::Image::from_icon_name(icon));
    }
    let label = gtk::Label::new(Some(title));
    label.add_css_class("heading");
    face.append(&label);
    let arrow = gtk::Image::new();
    face.append(&arrow);
    let button = gtk::ToggleButton::builder().child(&face).build();
    accessible_label(&button, title);
    let content = content.downgrade();
    let toggle = move |button: &gtk::ToggleButton| {
        let open = button.is_active();
        if let Some(content) = content.upgrade() {
            content.set_visible(open);
        }
        arrow.set_icon_name(Some(if open {
            "pan-up-symbolic"
        } else {
            "pan-down-symbolic"
        }));
        button.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
    };
    toggle(&button);
    button.connect_toggled(toggle);
    button
}

pub(super) fn section(title: &str, icon: &str) -> (gtk::Box, gtk::Label) {
    let root = gtk::Box::new(V, 6);
    root.add_css_class("vs-section");
    let heading = gtk::Box::new(H, 6);
    let image = gtk::Image::from_icon_name(icon);
    image.add_css_class("vs-accent");
    heading.append(&image);
    let caption = wrapping(title);
    caption.add_css_class("heading");
    heading.append(&caption);
    root.append(&heading);
    (root, caption)
}

/// A filtered card or a cell moved below its row must stop imposing a
/// minimum width. Never hold the row alive through its child's handlers.
pub(super) fn share_column(
    group: &gtk::SizeGroup,
    widget: &impl IsA<gtk::Widget>,
    line: Option<&gtk::Box>,
) {
    let line = line.map(|line| line.downgrade());
    let joined = Rc::new(Cell::new(false));
    let joining = joined.clone();
    let add = group.clone();
    widget.connect_map(move |cell| {
        if line
            .as_ref()
            .is_none_or(|line| cell.parent().and_downcast::<gtk::Box>() == line.upgrade())
            && !joining.replace(true)
        {
            add.add_widget(cell);
        }
    });
    let remove = group.clone();
    widget.connect_unmap(move |cell| {
        if joined.replace(false) {
            remove.remove_widget(cell);
        }
    });
}

#[derive(Clone)]
pub(super) struct Columns {
    pub id: gtk::SizeGroup,
    pub gain: gtk::SizeGroup,
    pub ceiling: gtk::SizeGroup,
    pub mute: gtk::SizeGroup,
    pub scale: gtk::SizeGroup,
    pub state: gtk::SizeGroup,
    pub destination: gtk::SizeGroup,
    pub details: gtk::SizeGroup,
}
impl Default for Columns {
    fn default() -> Self {
        let group = || gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        Self {
            id: group(),
            gain: group(),
            ceiling: group(),
            mute: group(),
            scale: group(),
            state: group(),
            destination: group(),
            details: group(),
        }
    }
}

impl Columns {
    pub fn legend(&self, ui: &Ui) -> gtk::Box {
        let line = gtk::Box::new(H, 4);
        line.set_margin_bottom(3);
        line.set_css_classes(&["vs-legend", "vs-muted", "heading"]);
        let add = |group: &gtk::SizeGroup, widget: &gtk::Widget| {
            share_column(group, widget, None);
            line.append(widget);
        };
        let tr = ui.tr;
        add(
            &self.id,
            gtk::Label::new(Some(tr.tr("Playback"))).upcast_ref(),
        );
        let scale = gtk::Grid::builder()
            .column_homogeneous(true)
            .hexpand(true)
            .build();
        scale.attach(&gtk::Label::new(None), 0, 0, 1, 1);
        let unity = gtk::Label::new(Some("1×"));
        unity.add_css_class("vs-accent");
        scale.attach(&unity, 1, 0, 2, 1);
        add(&self.scale, scale.upcast_ref());
        add(
            &self.gain,
            gtk::Label::new(Some(tr.tr("Gain"))).upcast_ref(),
        );
        add(
            &self.ceiling,
            gtk::Label::new(Some(tr.tr("Ceiling"))).upcast_ref(),
        );
        add(
            &self.mute,
            gtk::Label::builder()
                .width_request(16)
                .margin_start(8)
                .build()
                .upcast_ref(),
        );
        add(
            &self.state,
            gtk::Label::builder()
                .label(tr.tr("Mute"))
                .xalign(0.)
                .build()
                .upcast_ref(),
        );
        add(
            &self.destination,
            gtk::Label::builder()
                .label(tr.tr("Destination"))
                .xalign(0.)
                .hexpand(true)
                .build()
                .upcast_ref(),
        );
        add(&self.details, gtk::Label::new(None).upcast_ref());
        line
    }
}
