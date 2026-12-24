//! One GTK presentation. Keep expanders alive across samples and filters.
use crate::{
    backend::{Command, StartError, Update},
    i18n::Lang,
    model::{App, Filter},
};
use gtk4::{self as gtk, Align, Button, Label, ListBox, Orientation, prelude::*};
use libadwaita::{self as adw, prelude::*};
use std::{cell::Cell, collections::BTreeMap, rc::Rc};
use volume_scout_core::ApplicationId;
use volume_scout_native::ProfileDiagnostic;

type SendCommand = Rc<dyn Fn(Command)>;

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

fn text() -> Label {
    Label::builder()
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(64)
        .selectable(true)
        .build()
}

fn show(label: &Label, value: &str) {
    // Preserve selection when only a different playback changed.
    if label.text() != value {
        label.set_text(&value.replace('\0', "�"));
    }
    label.set_visible(!value.is_empty());
}

struct Row {
    widget: adw::ExpanderRow,
    details: Label,
    star: Button,
    favorite: Rc<Cell<bool>>,
}

impl Row {
    fn new(list: &ListBox, title: &str) -> Self {
        let title = title.replace(['\0', '\n', '\r'], " ");
        let widget = adw::ExpanderRow::builder()
            .use_markup(false)
            .title(title)
            .title_lines(1)
            .subtitle_lines(0)
            .build();
        let details = text();
        details.set_margin_start(18);
        details.set_margin_end(18);
        details.set_margin_top(12);
        details.set_margin_bottom(12);
        let child = gtk::ListBoxRow::builder()
            .activatable(false)
            .child(&details)
            .build();
        widget.add_row(&child);
        list.append(&widget);
        Self {
            widget,
            details,
            star: Button::new(),
            favorite: Rc::default(),
        }
    }

    fn app(list: &ListBox, app: &App, save: Save, send: SendCommand) -> Self {
        let row = Self::new(list, &app.label);
        let theme = gtk::IconTheme::for_display(&list.display());
        let icon = app
            .members
            .iter()
            .filter_map(|m| m.criteria.as_ref())
            .flat_map(|c| {
                let p = c.properties();
                [p.app_id, p.binary, p.name].into_iter().flatten()
            })
            .filter(|s| !s.contains(['/', '\0']))
            .find(|s| theme.has_icon(s))
            .unwrap_or("application-x-executable-symbolic");
        let image = gtk::Image::from_icon_name(icon);
        image.set_pixel_size(32);
        row.widget.add_prefix(&image);
        row.star.add_css_class("flat");
        row.star.set_valign(Align::Center);
        let favorite = row.favorite.clone();
        let id = app.id;
        row.star.connect_clicked(move |button| {
            if save.start() {
                button.set_sensitive(false);
                send(Command::Favorite(id, !favorite.get()));
            }
        });
        row.widget.add_suffix(&row.star);
        row
    }

    fn display(&self, lang: Lang, app: &App, update: &Update, pending: bool) {
        self.favorite.set(app.favorite);
        self.star.set_icon_name(if app.favorite {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        });
        self.star.set_tooltip_text(Some(lang.star(app.favorite)));
        self.star.set_sensitive(update.editable && !pending);
        self.widget
            .set_subtitle(&lang.app_summary(app, &update.snapshot));
        if self.widget.is_expanded() {
            show(&self.details, &lang.details(app, &update.snapshot));
        }
    }
}

pub struct Panel {
    pub root: adw::ToolbarView,
    lang: Lang,
    send: SendCommand,
    selector: gtk::DropDown,
    position: gtk::Adjustment,
    refresh: Button,
    status: Label,
    warning: Label,
    profile_notice: Label,
    note: Label,
    records: Label,
    list: ListBox,
    rows: BTreeMap<ApplicationId, Row>,
    unknown: Row,
    pub save: Save,
    changed: Rc<Cell<bool>>,
    current: Option<Update>,
}

impl Panel {
    pub fn new(lang: Lang, send: SendCommand) -> Self {
        let root = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        let refresh = Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some(lang.refresh()));
        refresh.set_sensitive(false);
        let commands = send.clone();
        refresh.connect_clicked(move |b| {
            b.set_sensitive(false);
            commands(Command::Refresh);
        });
        header.pack_end(&refresh);
        root.add_top_bar(&header);

        let content = gtk::Box::new(Orientation::Vertical, 12);
        content.set_margin_start(16);
        content.set_margin_end(16);
        content.set_margin_top(12);
        content.set_margin_bottom(20);
        let selector = gtk::DropDown::from_strings(&lang.views());
        let status = text();
        status.add_css_class("dim-label");
        status.add_css_class("caption");
        show(&status, lang.loading());
        let warning = text();
        warning.add_css_class("error");
        let profile_notice = text();
        let note = text();
        let records = text();
        let list = ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");
        let unknown = Row::new(&list, lang.unattributed());
        unknown.widget.set_visible(false);
        content.append(&selector);
        for label in [&status, &warning, &profile_notice, &note, &records] {
            content.append(label);
        }
        content.append(&list);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&adw::Clamp::builder().child(&content).build())
            .build();
        root.set_content(Some(&scroll));
        let changed = Rc::new(Cell::new(true));
        let redraw = changed.clone();
        let position = scroll.vadjustment();
        let top = position.clone();
        selector.connect_selected_notify(move |_| {
            top.set_value(0.);
            redraw.set(true);
        });
        Self {
            root,
            lang,
            send,
            selector,
            position,
            refresh,
            status,
            warning,
            profile_notice,
            note,
            records,
            list,
            rows: BTreeMap::new(),
            unknown,
            save: Save::default(),
            changed,
            current: None,
        }
    }

    pub fn failed(&self, error: StartError) {
        show(&self.status, "");
        show(&self.warning, self.lang.startup(error));
        self.selector.set_sensitive(false);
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
                    self.position.set_value(0.);
                }
            }
            self.current = Some(frame);
            self.changed.set(true);
        }
        if self.save.pending() && !self.save.should_close() {
            show(&self.status, self.lang.saving());
        }
        if !self.changed.replace(false) {
            return;
        }
        let Some(update) = &self.current else {
            return;
        };
        let lang = self.lang;
        let data = &update.snapshot;
        self.refresh.set_sensitive(!update.scanning);
        if !self.save.pending() {
            show(&self.status, lang.status(update.status));
        }
        let warnings = lang.warnings(update);
        if !warnings.is_empty() && self.warning.text() != warnings {
            self.position.set_value(0.);
        }
        show(&self.warning, &warnings);
        if let Some(diagnostic) = update.profile_diagnostic {
            let message = lang.profile_message(diagnostic);
            if matches!(diagnostic, ProfileDiagnostic::Line(_, problem) if problem.is_warning()) {
                self.profile_notice.remove_css_class("error");
            } else {
                self.profile_notice.add_css_class("error");
                if self.profile_notice.text() != message {
                    self.position.set_value(0.);
                }
            }
            show(&self.profile_notice, &message);
        } else {
            show(&self.profile_notice, "");
        }
        let filter = match self.selector.selected() {
            0 => Some(Filter::Main),
            1 => Some(Filter::All),
            2 => Some(Filter::Protection),
            _ => None,
        };
        let Some(filter) = filter else {
            self.list.set_visible(false);
            self.note.set_visible(false);
            let records = if self.selector.selected() == 3 {
                lang.profiles(data)
            } else {
                lang.history(data)
            };
            show(&self.records, &records);
            return;
        };
        self.records.set_visible(false);
        let unknown = data.unattributed.as_deref().unwrap_or_default();
        let mut any = !unknown.is_empty() && filter != Filter::Protection;
        self.unknown.widget.set_visible(any);
        if any {
            self.unknown
                .widget
                .set_subtitle(&lang.summary(Some(unknown)));
            show(&self.unknown.details, &lang.playbacks(unknown, None));
        }
        // The session never removes known applications or recycles handles.
        for app in &data.apps {
            let visible = filter.includes(app);
            if !visible {
                if let Some(row) = self.rows.get(&app.id) {
                    row.widget.set_visible(false);
                }
                continue;
            }
            any = true;
            let row = self.rows.entry(app.id).or_insert_with(|| {
                let row = Row::app(&self.list, app, self.save.clone(), self.send.clone());
                let redraw = self.changed.clone();
                row.widget
                    .connect_expanded_notify(move |_| redraw.set(true));
                row
            });
            row.widget.set_visible(true);
            row.display(lang, app, update, self.save.pending());
        }
        self.list.set_visible(any);
        show(
            &self.note,
            if !any {
                lang.empty()
            } else if filter == Filter::Protection {
                lang.choices(data.suspended)
            } else {
                ""
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::Save;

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
