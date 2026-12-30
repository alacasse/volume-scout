//! Window events, an application journal and the independent startup import.
mod inspector;
mod links;
mod matrix;
mod model;
mod receipt;
mod rows;
#[cfg(test)]
mod tests;

use crate::{
    Journal, Ui,
    common::{accessible_label, breakpoint, preserve_focus, restore_focus, selection_bounds},
    i18n::Lang,
    wire,
};
use adw::prelude::*;
use gtk::{
    Orientation::{Horizontal as H, Vertical as V},
    gdk,
    pango::EllipsizeMode,
};
use inspector::{Inspector, container};
use model::{Page, Results, Row};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

#[derive(Default)]
struct Sources {
    live: Page,
    imported: Page,
    journal: Option<Page>,
    recent: Vec<Rc<Row>>,
    archive: Option<Vec<Rc<Row>>>,
    failed: bool,
}

pub(crate) struct History(Rc<View>);

struct View {
    tr: Lang,
    root: gtk::Box,
    split: adw::NavigationSplitView,
    controls: Controls,
    table: Table,
    detail: Detail,
    sources: RefCell<Sources>,
    shown: RefCell<Vec<Rc<Row>>>,
    summary: RefCell<String>,
    opening: Cell<bool>,
    restoring: Cell<bool>,
    returning: Cell<bool>,
    imported: Cell<bool>,
}

struct Controls {
    tools: gtk::ScrolledWindow,
    top: gtk::Box,
    title: gtk::Box,
    scope: gtk::Label,
    source: gtk::Box,
    import: gtk::ToggleButton,
    search: gtk::SearchEntry,
    filters: gtk::FlowBox,
    buttons: Vec<gtk::ToggleButton>,
    rule: gtk::Separator,
    names: [&'static str; 8],
}
struct Table {
    page: adw::NavigationPage,
    common: gtk::Label,
    summary: gtk::Label,
    order: gtk::Button,
    list: gtk::ListBox,
    empty: gtk::Label,
    reset: gtk::Button,
    scroll: Scroll,
}
struct Detail {
    page: adw::NavigationPage,
    inspector: Inspector,
    pane: gtk::Box,
    prompt: gtk::Label,
    scroll: Scroll,
    reveal: gtk::Button,
    prev: gtk::Button,
    next: gtk::Button,
    stamp: gtk::Box,
    clock: gtk::Label,
    position: gtk::Label,
}

// A hidden pane may change source twice before its next allocation.
struct Scroll {
    window: gtk::ScrolledWindow,
    pending: Rc<Cell<Option<(f64, bool)>>>,
}
impl Scroll {
    fn new(child: &impl IsA<gtk::Widget>) -> Self {
        Self {
            window: gtk::ScrolledWindow::builder()
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(child)
                .build(),
            pending: Rc::default(),
        }
    }
    fn saved(&self) -> f64 {
        self.pending
            .get()
            .map_or_else(|| self.window.vadjustment().value(), |(offset, _)| offset)
    }
    fn restore(&self, offset: f64) {
        self.window.vadjustment().set_value(offset);
        if offset == 0. && self.pending.get().is_none() {
            return;
        }
        if self.pending.replace(Some((offset, false))).is_some() {
            return;
        }
        let pending = self.pending.clone();
        self.window.add_tick_callback(move |win, _| {
            let Some((offset, ready)) = pending.get() else {
                return glib::ControlFlow::Break;
            };
            if !ready || !win.is_mapped() {
                pending.set(Some((offset, win.is_mapped())));
                return glib::ControlFlow::Continue;
            }
            pending.set(None);
            if offset != 0. {
                win.vadjustment().set_value(offset);
            }
            glib::ControlFlow::Break
        });
    }
}

fn wrap_button(button: &impl IsA<gtk::Button>) {
    if let Some(label) = button.child().and_downcast::<gtk::Label>() {
        label.set_wrap(true);
        label.set_justify(gtk::Justification::Center);
    }
}

impl Controls {
    fn new(tr: Lang, root: &gtk::Box) -> Self {
        let top = container(H, 0, &["vs-h-tools"]);
        let title = container(H, 0, &[]);
        let scope = gtk::Label::builder()
            .xalign(0.)
            .single_line_mode(true)
            .ellipsize(EllipsizeMode::End)
            .css_classes(["title-3"])
            .build();
        title.append(&scope);
        let source = container(H, 0, &["vs-segments"]);
        let window = gtk::ToggleButton::builder()
            .name("history-window")
            .label(tr.tr("Window"))
            .active(true)
            .css_classes(["flat"])
            .build();
        let import = gtk::ToggleButton::builder()
            .name("history-import")
            .label(tr.tr("Imported"))
            .group(&window)
            .css_classes(["flat"])
            .build();
        source.append(&window);
        source.append(&import);
        title.append(&source);
        top.append(&title);
        let search = gtk::SearchEntry::builder()
            .name("history-search")
            .hexpand(true)
            .width_chars(4)
            .build();
        top.append(&search);
        let tools = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .focusable(false)
            .child(&top)
            .build();
        root.append(&tools);
        let filters = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(2)
            .max_children_per_line(8)
            .css_classes(["vs-filters"])
            .build();
        let names = [
            tr.tr("All"),
            tr.tr("Gain"),
            tr.tr("Ceiling"),
            tr.tr("Links"),
            tr.tr("Mute"),
            tr.tr("Channels"),
            tr.tr("Positions"),
            tr.tr("Settings tracking"),
        ];
        let mut buttons: Vec<gtk::ToggleButton> = vec![];
        for id in [
            "all", "gain", "ceiling", "links", "mute", "channels", "map", "tracking",
        ] {
            let button = gtk::ToggleButton::builder()
                .name(format!("history-filter-{id}"))
                .hexpand(true)
                .css_classes(["flat"])
                .build();
            if let Some(first) = buttons.first() {
                button.set_group(Some(first));
            } else {
                button.set_active(true);
            }
            filters.append(&button);
            button.parent().unwrap().set_focusable(false);
            buttons.push(button);
        }
        root.append(&filters);
        let rule = gtk::Separator::new(H);
        rule.add_css_class("vs-h-filter-rule");
        root.append(&rule);
        Self {
            top,
            title,
            scope,
            source,
            import,
            search,
            tools,
            filters,
            buttons,
            names,
            rule,
        }
    }
}

impl Table {
    fn new(tr: Lang) -> Self {
        let info = container(H, 6, &["vs-h-info"]);
        let common = gtk::Label::builder()
            .name("history-common")
            .xalign(0.)
            .hexpand(true)
            .single_line_mode(true)
            .ellipsize(EllipsizeMode::Middle)
            .css_classes(["vs-h-name"])
            .build();
        let summary = gtk::Label::builder()
            .xalign(0.)
            .css_classes(["caption", "vs-muted"])
            .build();
        let order = gtk::Button::builder()
            .name("history-sort")
            .css_classes(["flat", "caption"])
            .build();
        info.append(&common);
        info.append(&summary);
        info.append(&order);
        let list = gtk::ListBox::builder()
            .name("history-list")
            .selection_mode(gtk::SelectionMode::Browse)
            .show_separators(false)
            .css_classes(["vs-journal"])
            .build();
        let empty = gtk::Label::builder()
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        let reset = gtk::Button::builder()
            .name("history-reset")
            .halign(gtk::Align::Center)
            .build();
        let placeholder = gtk::Box::builder()
            .orientation(V)
            .spacing(10)
            .valign(gtk::Align::Center)
            .margin_start(10)
            .margin_end(10)
            .build();
        placeholder.append(&empty);
        placeholder.append(&reset);
        list.set_placeholder(Some(&placeholder));
        let scroll = Scroll::new(&list);
        let table = container(V, 0, &["card", "vs-h-table"]);
        table.append(&info);
        table.append(&gtk::Separator::new(H));
        table.append(&scroll.window);
        let page = adw::NavigationPage::new(&table, tr.tr("Events"));
        Self {
            page,
            common,
            summary,
            order,
            list,
            empty,
            reset,
            scroll,
        }
    }
}

impl Detail {
    fn new(ui: Ui) -> Self {
        let tr = ui.tr;
        let inspector = Inspector::new(ui);
        let pane = container(V, 0, &[]);
        let scroll = Scroll::new(&inspector.root);
        let dock = container(H, 6, &["vs-h-dock"]);
        let reveal = gtk::Button::builder()
            .name("history-show-list")
            .halign(gtk::Align::Start)
            .css_classes(["flat"])
            .build();
        let prev = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text(tr.tr("Previous row"))
            .build();
        let next = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text(tr.tr("Next row"))
            .build();
        let stamp = container(H, 0, &[]);
        let clock = gtk::Label::builder()
            .name("history-event-time")
            .css_classes(["vs-h-name", "numeric"])
            .build();
        let position = gtk::Label::builder().css_classes(["vs-muted"]).build();
        stamp.append(&clock);
        stamp.append(&position);
        dock.append(&reveal);
        dock.append(&stamp);
        dock.append(&prev);
        dock.append(&next);
        pane.append(&dock);
        pane.append(&scroll.window);
        let detail = container(V, 0, &["vs-wash", "vs-h-detail"]);
        let prompt = gtk::Label::builder()
            .vexpand(true)
            .css_classes(["dim-label"])
            .build();
        detail.append(&pane);
        detail.append(&prompt);
        let page = adw::NavigationPage::new(&detail, tr.ctx("event view", "Details"));
        Self {
            page,
            inspector,
            pane,
            prompt,
            scroll,
            reveal,
            prev,
            next,
            stamp,
            clock,
            position,
        }
    }
}

impl History {
    pub fn new(ui: Ui) -> Self {
        let tr = ui.tr;
        let root = container(V, 0, &["vs-history"]);
        let controls = Controls::new(tr, &root);
        let table = Table::new(tr);
        let detail = Detail::new(ui);
        let split = adw::NavigationSplitView::builder()
            .sidebar(&table.page)
            .content(&detail.page)
            .min_sidebar_width(290.)
            .max_sidebar_width(470.)
            .sidebar_width_fraction(0.4)
            .build();
        let bin = adw::BreakpointBin::builder()
            .child(&split)
            .vexpand(true)
            .height_request(140)
            .width_request(260)
            .build();
        let narrow = breakpoint(680);
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        bin.add_breakpoint(narrow);
        preserve_focus(&bin, &split);
        root.append(&bin);
        let view = Rc::new(View {
            tr,
            root,
            controls,
            table,
            detail,
            split,
            sources: RefCell::default(),
            shown: RefCell::default(),
            summary: RefCell::default(),
            opening: Cell::default(),
            restoring: Cell::default(),
            returning: Cell::default(),
            imported: Cell::default(),
        });
        view.connect();
        view.switch();
        Self(view)
    }
    pub fn root(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }
    pub fn navigate(&self, request: Option<Journal>) {
        let v = &self.0;
        let Some(journal) = request else {
            v.opening.set(false);
            let scoped = v.sources.borrow_mut().journal.take().is_some();
            if scoped {
                v.switch();
            }
            return;
        };
        v.save_offsets();
        v.sources.borrow_mut().journal = Some(Page {
            app: Some(journal.app_id),
            query: journal
                .opening
                .map_or_else(String::new, |id| format!("#{id}")),
            ..Page::default()
        });
        let title = v.tr.fmt(
            "Journal · {name}",
            &[("name", &journal.name.replace('\0', "�"))],
        );
        v.controls.scope.set_text(&title);
        v.controls.scope.set_tooltip_text(Some(&title));
        // Wait for the incoming frame before selecting a row.
        v.opening.set(true);
    }
    pub fn update(&self, frame: Rc<wire::Update>) {
        let v = &self.0;
        v.update(&frame.snapshot.history, frame.history_failed, &frame.recent);
    }
}

impl View {
    fn page<T>(&self, action: impl FnOnce(&mut Page) -> T) -> T {
        let mut sources = self.sources.borrow_mut();
        let p = if let Some(journal) = &mut sources.journal {
            journal
        } else if self.imported.get() {
            &mut sources.imported
        } else {
            &mut sources.live
        };
        action(p)
    }
    fn archive(&self) -> bool {
        self.imported.get() && self.sources.borrow().journal.is_none()
    }
    fn save_offsets(&self) {
        self.page(|p| p.offsets = [self.table.scroll.saved(), self.detail.scroll.saved()]);
    }
    fn update(&self, archive: &[wire::HistoryEntry], failed: bool, events: &[wire::Event]) {
        let mut sources = self.sources.borrow_mut();
        let first = sources.archive.is_none();
        if first {
            sources.archive = Some(archive.iter().map(Row::imported).collect());
            sources.failed = failed;
        }
        let opening = self.opening.replace(false);
        let recent = model::reconcile(self.tr, &sources.recent, events);
        if !first
            && !opening
            && recent.len() == sources.recent.len()
            && recent
                .iter()
                .zip(&sources.recent)
                .all(|(a, b)| Rc::ptr_eq(a, b))
        {
            return;
        }
        sources.recent = recent;
        drop(sources);
        if opening {
            self.switch();
            if self.table.list.selected_row().is_some() {
                self.split.set_show_content(true);
            }
        } else if first || !self.archive() {
            self.render(false, false);
        }
    }

    fn connect(self: &Rc<Self>) {
        let v = self;
        self.controls.import.connect_toggled(glib::clone!(
            #[weak]
            v,
            move |button| {
                v.save_offsets();
                v.imported.set(button.is_active());
                v.switch();
            }
        ));
        for (index, button) in self.controls.buttons.iter().enumerate() {
            button.connect_toggled(glib::clone!(
                #[weak]
                v,
                move |b| {
                    if b.is_active() && !v.restoring.get() {
                        v.page(|p| p.category = index);
                        v.render(true, false);
                    }
                }
            ));
        }
        self.controls.search.connect_changed(glib::clone!(
            #[weak]
            v,
            move |search| {
                if !v.restoring.get() {
                    v.page(|p| p.query = search.text().into());
                    v.render(true, false);
                }
            }
        ));
        self.table.order.connect_clicked(glib::clone!(
            #[weak]
            v,
            move |_| {
                v.page(|p| p.oldest_first = !p.oldest_first);
                v.render(true, false);
            }
        ));
        self.table.reset.connect_clicked(glib::clone!(
            #[weak]
            v,
            move |_| {
                v.page(|p| {
                    p.query.clear();
                    p.category = 0;
                    p.selected = None;
                    p.offsets = [0.; 2];
                });
                v.switch();
                v.controls.search.grab_focus();
            }
        ));
        self.table.list.connect_row_activated(glib::clone!(
            #[weak]
            v,
            move |list, row| {
                list.select_row(Some(row));
                v.split.set_show_content(true);
            }
        ));
        self.table.list.connect_row_selected(glib::clone!(
            #[weak]
            v,
            move |_, row| {
                if let Some(row) = row
                    && !v.restoring.get()
                {
                    v.inspect(row.index() as usize);
                }
            }
        ));
        self.table.page.connect_shown(glib::clone!(
            #[weak]
            v,
            move |_| {
                if v.returning.replace(false)
                    && let Some(row) = v.table.list.selected_row()
                {
                    row.grab_focus();
                }
            }
        ));
        for (button, offset) in [
            (&self.detail.prev, -1),
            (&self.detail.reveal, 0),
            (&self.detail.next, 1),
        ] {
            button.connect_clicked(glib::clone!(
                #[weak]
                v,
                move |_| v.move_row(offset)
            ));
        }
        self.detail
            .inspector
            .technical
            .connect_expanded_notify(glib::clone!(
                #[weak]
                v,
                move |exp| {
                    if exp.is_expanded() {
                        v.split.set_show_content(true);
                    }
                }
            ));

        // The split can select the entire label during collapse before the
        // breakpoint bin records focus. Restore its original range first.
        let selection = Rc::new(RefCell::new(None));
        self.split.connect_unmap(glib::clone!(
            #[strong]
            selection,
            move |split| {
                selection.replace(
                    split
                        .root()
                        .and_then(|r| r.focus())
                        .and_downcast::<gtk::Label>()
                        .filter(|l| l.is_ancestor(split))
                        .and_then(|l| selection_bounds(&l).map(|range| (l.downgrade(), range))),
                );
            }
        ));
        self.split.connect_collapsed_notify(glib::clone!(
            #[weak]
            v,
            move |split| {
                v.layout();
                if let Some((target, (a, b))) = selection.take()
                    && let Some(label) = target.upgrade()
                    && split.root().and_then(|r| r.focus()).as_ref() == Some(label.upcast_ref())
                {
                    label.select_region(a, b);
                }
            }
        ));
        self.split.connect_show_content_notify(glib::clone!(
            #[weak]
            v,
            move |_| v.layout()
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            v,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                if key == gdk::Key::Escape && v.split.is_collapsed() && v.split.shows_content() {
                    v.move_row(0);
                    return glib::Propagation::Stop;
                }
                if key.to_lower() == gdk::Key::f
                    && mods & gtk::accelerator_get_default_mod_mask()
                        == gdk::ModifierType::CONTROL_MASK
                {
                    v.split.set_show_content(false);
                    v.controls.search.grab_focus();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        self.root.add_controller(keys);
    }

    fn move_row(&self, offset: i32) {
        let list = &self.table.list;
        let Some(row) = list.selected_row() else {
            return;
        };
        let index = row.index() + offset;
        if index < 0 {
            return;
        }
        let Some(target) = list.row_at_index(index) else {
            return;
        };
        list.select_row(Some(&target));
        if offset == 0 {
            if self.split.is_collapsed() {
                self.returning.set(true);
                self.split.set_show_content(false);
            } else {
                target.grab_focus();
            }
        }
        reveal_row(&target, &self.table.scroll.window);
    }

    fn layout(&self) {
        let c = &self.controls;
        let d = &self.detail;
        let narrow = self.split.is_collapsed();
        let axis = if narrow { V } else { H };
        c.top.set_orientation(axis);
        c.scope.set_hexpand(narrow);
        c.scope.set_max_width_chars(if narrow { -1 } else { 48 });
        d.stamp.set_orientation(axis);
        d.stamp.set_spacing(if narrow { 0 } else { 8 });
        d.stamp.set_hexpand(!narrow);
        d.position.set_xalign(if narrow { 0.5 } else { 0. });
        d.reveal.set_hexpand(narrow);
        let controls = !(narrow && self.split.shows_content());
        c.tools.set_visible(controls);
        if narrow {
            self.root.add_css_class("vs-h-narrow");
        } else {
            self.root.remove_css_class("vs-h-narrow");
        }
        c.top.set_spacing(if narrow { 8 } else { 18 });
        c.title.set_spacing(if narrow { 4 } else { 16 });
        c.search.set_visible(controls);
        let live = !self.archive();
        c.filters.set_visible(controls && live);
        c.rule.set_visible(controls && live);
        let title = if narrow {
            let title = if live {
                self.tr.tr("List & filters")
            } else {
                self.tr.tr("List")
            };
            d.reveal.set_label(title);
            d.reveal.set_tooltip_text(None);
            wrap_button(&d.reveal);
            title
        } else {
            let title = self.tr.tr("Find selection");
            d.reveal.set_icon_name("view-list-symbolic");
            d.reveal.set_tooltip_text(Some(title));
            title
        };
        accessible_label(&d.reveal, title);
    }

    fn switch(&self) {
        let c = &self.controls;
        let tr = self.tr;
        let imported = self.archive();
        let (scoped, query, category) =
            self.page(|p| (p.app.is_some(), p.query.clone(), p.category));
        c.source.set_visible(!scoped);
        if !scoped {
            c.scope.set_text(tr.tr("History"));
            c.scope.set_tooltip_text(None);
        }
        let search = tr.tr("Search titles or keys");
        c.search.set_tooltip_text(Some(if imported {
            search
        } else {
            tr.tr("Search by time, text or exact playback number (#11)")
        }));
        c.search.set_placeholder_text(Some(if imported {
            search
        } else {
            tr.tr("Search or enter #11")
        }));
        self.table.order.set_visible(!imported);
        self.split.set_show_content(false);
        self.restoring.set(true);
        c.search.set_text(&query);
        c.buttons[category].set_active(true);
        self.restoring.set(false);
        self.layout();
        self.render(true, true);
    }

    fn describe(&self, results: &Results) {
        let tr = self.tr;
        let imported = self.archive();
        let (category, oldest, scoped) =
            self.page(|p| (p.category, p.oldest_first, p.app.is_some()));
        for (i, button) in self.controls.buttons.iter().enumerate() {
            let count = results.counts[i];
            let caption = format!("{}  {count}", self.controls.names[i]);
            if button.label().as_deref() != Some(&caption) {
                button.set_label(&caption);
                wrap_button(button);
            }
            button.set_sensitive(i == 0 || count > 0 || i == category);
        }
        let table = &self.table;
        table.order.set_label(if oldest {
            tr.tr("Oldest first ↑")
        } else {
            tr.tr("Newest first ↓")
        });
        let coverage = if imported {
            tr.tr("Imported at startup · File order")
        } else {
            tr.tr("Identified playbacks · Up to 200 events per type")
        };
        let common = results.common.as_deref();
        table.common.set_text(common.unwrap_or(""));
        table.common.set_tooltip_text(common);
        table.common.set_visible(common.is_some());
        table.summary.set_hexpand(common.is_none());
        table
            .summary
            .set_wrap(common.is_none() || results.selected.is_none());
        table.summary.set_tooltip_text(Some(coverage));
        let total = results.total;
        let n = results.shown.len();
        let count = if n == total {
            total.to_string()
        } else {
            format!("{n} / {total}")
        };
        let summary = if imported {
            format!(
                "{} · {}",
                tr.plural_fmt(
                    "{count} entry",
                    "{count} entries",
                    total,
                    &[("count", &count)]
                ),
                tr.tr("File order")
            )
        } else if common.is_some() {
            count
        } else {
            tr.plural_fmt(
                "{count} event",
                "{count} events",
                total,
                &[("count", &count)],
            )
        };
        table
            .summary
            .set_text(if results.selected.is_none() && n > 0 {
                tr.tr("Selection unavailable. Select a row.")
            } else {
                &summary
            });
        self.summary.replace(summary);
        table
            .empty
            .set_text(if imported && self.sources.borrow().failed {
                tr.tr("Could not read history")
            } else if total > 0 {
                tr.tr("No matches")
            } else if scoped {
                tr.tr("No recent changes for this application")
            } else if imported {
                tr.tr("No visible imported records")
            } else {
                tr.tr("No changes observed yet")
            });
        table.reset.set_label(if imported {
            tr.tr("Show all entries")
        } else {
            tr.tr("Show all changes")
        });
        table.reset.set_visible(total > 0 && n == 0);
        self.detail.prompt.set_text(if n > 0 {
            tr.tr("Select an event")
        } else {
            tr.tr("No details available")
        });
    }

    fn render(&self, reset: bool, restore: bool) {
        let results = {
            let sources = self.sources.borrow();
            let (page, rows) = if let Some(journal) = &sources.journal {
                (journal, sources.recent.as_slice())
            } else if self.imported.get() {
                (
                    &sources.imported,
                    sources.archive.as_deref().unwrap_or_default(),
                )
            } else {
                (&sources.live, sources.recent.as_slice())
            };
            page.matching(rows, reset && !restore)
        };
        self.describe(&results);
        let list = &self.table.list;
        let focused = list.focus_child().is_some();
        if results.selected.is_none() {
            self.split.set_show_content(false);
            if self.root.is_mapped() && (focused || self.detail.pane.focus_child().is_some()) {
                self.controls.search.grab_focus();
            }
            self.detail.inspector.clear();
        }
        self.detail.pane.set_visible(results.selected.is_some());
        self.detail.prompt.set_visible(results.selected.is_none());

        // GTK may select a nearby row when a focused row is removed.
        // Block those intermediate signals until the whole list is coherent.
        self.restoring.set(true);
        let old = self.shown.take();
        let mut keep = HashMap::new();
        if !reset {
            for row in &results.shown {
                keep.insert(row.key, row);
            }
        }
        let mut retained = std::collections::HashSet::new();
        for (i, row) in old.iter().enumerate().rev() {
            if keep.get(&row.key).is_some_and(|new| Rc::ptr_eq(row, new)) {
                retained.insert(row.key);
            } else if let Some(widget) = list.row_at_index(i as i32) {
                list.remove(&widget);
            }
        }
        for (i, row) in results.shown.iter().enumerate() {
            if !retained.contains(&row.key) {
                list.insert(&rows::build(row, &self.table.common, &self.split), i as i32);
            }
        }
        self.shown.replace(results.shown);
        if let Some(index) = results.selected {
            let selected = list.row_at_index(index as i32).unwrap();
            list.select_row(Some(&selected));
            self.inspect(index);
            if focused
                && self.root.is_mapped()
                && !retained.contains(&self.shown.borrow()[index].key)
            {
                restore_focus(&selected, None);
            }
        } else {
            list.unselect_all();
        }
        self.restoring.set(false);
        if restore {
            let [list, detail] = self.page(|p| p.offsets);
            self.table.scroll.restore(list);
            if results.selected.is_some() {
                self.detail.scroll.restore(detail);
            }
        } else if reset {
            self.table.scroll.restore(0.);
            if let Some(selected) = list.selected_row() {
                let window = self.table.scroll.window.downgrade();
                selected.add_tick_callback(move |row, _| {
                    if row.height() <= 0 {
                        return glib::ControlFlow::Continue;
                    }
                    if let Some(window) = window.upgrade() {
                        reveal_row(row, &window);
                    }
                    glib::ControlFlow::Break
                });
            }
        }
    }

    fn inspect(&self, index: usize) {
        let shown = self.shown.borrow();
        let Some(row) = shown.get(index) else {
            return;
        };
        let same = self.page(|p| p.selected.replace(row.key) == Some(row.key));
        let d = &self.detail;
        d.pane.set_visible(true);
        d.prompt.set_visible(false);
        self.table.summary.set_text(&self.summary.borrow());
        if d.inspector.show(row) && !same {
            d.scroll.restore(0.);
        }
        d.clock.set_visible(!row.record.time.is_empty());
        d.clock.set_text(&row.record.time);
        d.position
            .set_text(&format!("{} / {}", index + 1, shown.len()));
        d.prev.set_sensitive(index > 0);
        d.next.set_sensitive(index + 1 < shown.len());
    }
}

fn reveal_row(row: &gtk::ListBoxRow, window: &gtk::ScrolledWindow) {
    if row.is_selected() && row.height() > 0 {
        let y = row.allocation().y();
        window
            .vadjustment()
            .clamp_page(y.into(), (y + row.height()).into());
    }
}
