//! App IDs own disclosure state and actions, even while a filter hides a card.
use super::{Columns, Comparison, digest, disclosure, lookup, matches, section, show, wrapping};
use crate::{Intent, Journal, Ui, common::accessible_label, i18n::Lang, wire};
use gtk::{
    Orientation::{Horizontal, Vertical},
    prelude::*,
};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(super) struct Cards {
    pub(super) root: gtk::Box,
    ui: Ui,
    columns: Columns,
    rows: HashMap<wire::AppId, Card>,
    unattributed: Card,
    empty: gtk::Label,
}

impl Cards {
    pub(super) fn new(ui: &Ui) -> Self {
        let root = gtk::Box::new(Vertical, 0);
        root.add_css_class("vs-cards");
        let empty = wrapping("");
        empty.set_widget_name("home-empty");
        empty.set_xalign(0.5);
        empty.set_margin_top(32);
        empty.add_css_class("vs-muted");
        root.append(&empty);
        let columns = Columns::default();
        let unattributed = Card::new(ui, None, &columns);
        unattributed.root.set_visible(false);
        root.append(&unattributed.root);
        Self {
            root,
            ui: ui.clone(),
            columns,
            rows: HashMap::new(),
            unattributed,
            empty,
        }
    }

    pub(super) fn update(&mut self, frame: &Rc<wire::Update>, show_all: bool, query: &str) {
        let data = &frame.snapshot;
        let query = if show_all {
            query.trim().to_lowercase()
        } else {
            String::new()
        };
        let group = &data.unattributed_group;
        let unknown = data.unattributed.as_deref().unwrap_or_default();
        let mut visible = !unknown.is_empty() && matches(group, &query);
        self.unattributed.root.set_visible(visible);
        self.unattributed.readings(self.ui.tr, None, unknown, group);

        let present: HashSet<_> = data.apps.iter().map(|app| app.id).collect();
        self.rows.retain(|id, card| {
            let keep = present.contains(id);
            if !keep {
                self.root.remove(&card.root);
            }
            keep
        });
        for app in &data.apps {
            let include = (show_all || app.main) && matches(&app.group, &query);
            if !include && !self.rows.contains_key(&app.id) {
                continue;
            }
            visible |= include;
            let card = self.rows.entry(app.id).or_insert_with(|| {
                let card = Card::new(&self.ui, Some(app), &self.columns);
                self.root.append(&card.root);
                self.root
                    .reorder_child_after(&self.unattributed.root, Some(&card.root));
                card
            });
            // A reference can disappear and be replaced while its card is hidden.
            card.root.set_visible(include);
            card.update(&self.ui, app, frame.editable);
        }
        let text: &str = match &group.empty_text {
            Some(empty) if !visible && !query.is_empty() => &empty.search,
            Some(empty) if !visible && show_all => &empty.all,
            Some(empty) if !visible => &empty.main,
            _ => "",
        };
        show(&self.empty, text);
    }
}

struct Card {
    root: gtk::Box,
    status: gtk::Label,
    live: gtk::Box,
    differences: gtk::Label,
    comparison: Rc<Comparison>,
    controls: Option<AppControls>,
}

impl Card {
    fn new(ui: &Ui, owner: Option<&wire::Application>, columns: &Columns) -> Self {
        let root = gtk::Box::new(Vertical, 0);
        root.add_css_class("card");
        let header = gtk::Box::new(Horizontal, 3);
        header.add_css_class("vs-app-head");
        root.append(&header);
        let contents = gtk::Box::new(Horizontal, 9);
        header.append(&contents);
        let name = match owner {
            Some(app) => {
                root.set_widget_name(&format!("home-card-{}", app.id));
                app.label.replace(['\0', '\n', '\r'], " ")
            }
            None => {
                root.set_widget_name("home-unattributed");
                ui.tr.tr("Unattributed playbacks").to_owned()
            }
        };
        contents.append(&app_icon(&root, owner, &name));
        let info = gtk::Box::new(Vertical, 2);
        info.set_hexpand(true);
        let title = wrapping(&name);
        title.add_css_class("title-3");
        info.append(&title);
        let status = wrapping("");
        status.set_widget_name("home-status");
        status.set_halign(gtk::Align::Start);
        status.add_css_class("vs-muted");
        info.append(&status);
        contents.append(&info);

        let live = gtk::Box::new(Vertical, 3);
        live.add_css_class("vs-app-live");
        live.set_visible(false);
        root.append(&live);
        let banner = gtk::Box::new(Horizontal, 7);
        banner.set_margin_bottom(4);
        banner.add_css_class("vs-digest");
        banner.add_css_class(if owner.is_some() {
            "vs-mint"
        } else {
            "vs-lilac"
        });
        banner.append(&gtk::Image::from_icon_name("dialog-information-symbolic"));
        let differences = wrapping("");
        differences.set_hexpand(true);
        banner.append(&differences);
        differences
            .bind_property("visible", &banner, "visible")
            .sync_create()
            .build();
        let explanation = ui
            .tr
            .tr("Only known readings are compared. These settings do not establish audibility.");
        differences.set_tooltip_text(Some(explanation));
        differences.update_property(&[gtk::accessible::Property::Description(explanation)]);
        live.append(&banner);
        let controls = owner.map(|app| AppControls::new(ui, name, app, &header, &root));
        let comparison = Comparison::new(ui, &live, columns, &header, &contents, &differences);
        Self {
            root,
            status,
            live,
            differences,
            comparison,
            controls,
        }
    }

    fn update(&mut self, ui: &Ui, app: &wire::Application, editable: bool) {
        if let Some(controls) = &mut self.controls {
            controls.update(ui, app, editable);
        }
        for style in ["vs-amber", "vs-pill"] {
            if app.open.is_none() {
                self.status.add_css_class(style);
            } else {
                self.status.remove_css_class(style);
            }
        }
        self.readings(
            ui.tr,
            Some(app),
            app.open.as_deref().unwrap_or_default(),
            &app.group,
        );
    }

    fn readings(
        &self,
        tr: Lang,
        owner: Option<&wire::Application>,
        playbacks: &[wire::Playback],
        group: &wire::Group,
    ) {
        show(&self.status, &group.summary);
        show(&self.differences, &digest(tr, group));
        self.comparison.update(owner, playbacks, group);
        self.live.set_visible(!playbacks.is_empty());
    }
}

fn app_icon(root: &gtk::Box, owner: Option<&wire::Application>, name: &str) -> gtk::Widget {
    let image = |icon: &str| {
        let image = gtk::Image::from_icon_name(icon);
        image.set_pixel_size(36);
        image.upcast::<gtk::Widget>()
    };
    let Some(app) = owner else {
        return image("audio-x-generic-symbolic");
    };
    let theme = gtk::IconTheme::for_display(&root.display());
    for criteria in app
        .members
        .iter()
        .filter_map(|member| member.criteria.as_ref())
    {
        for icon in [&criteria.app_id, &criteria.binary, &criteria.name]
            .into_iter()
            .flatten()
        {
            if !icon.is_empty() && !icon.contains(['/', '\0']) && theme.has_icon(icon) {
                return image(icon);
            }
        }
    }
    adw::Avatar::new(36, Some(name), true).upcast()
}

/// Unattributed openings have neither an app journal nor a source drawer.
struct AppControls {
    star: gtk::Button,
    favorite: Rc<Cell<bool>>,
    identities: gtk::Box,
    sections: Vec<Source>,
    report: gtk::Label,
}

impl AppControls {
    fn new(
        ui: &Ui,
        name: String,
        app: &wire::Application,
        header: &gtk::Box,
        root: &gtk::Box,
    ) -> Self {
        let id = app.id;
        let actions = gtk::Box::new(Horizontal, 3);
        header.append(&actions);
        let face = gtk::Box::new(Horizontal, 5);
        face.append(&gtk::Image::from_icon_name("document-open-recent-symbolic"));
        face.append(&gtk::Label::new(Some(ui.tr.tr("Journal"))));
        let history = gtk::Button::new();
        history.set_child(Some(&face));
        history.set_valign(gtk::Align::Center);
        history.set_widget_name("app-journal");
        history.add_css_class("suggested-action");
        let tip = ui.tr.fmt("Change journal · {name}", &[("name", &name)]);
        history.set_tooltip_text(Some(&tip));
        accessible_label(&history, &tip);
        let journal_ui = ui.clone();
        history.connect_clicked(move |_| {
            journal_ui.send(Intent::Journal(Journal {
                app_id: id,
                name: name.clone(),
                opening: None,
            }));
        });
        actions.append(&history);
        let favorite = Rc::new(Cell::new(app.favorite));
        let star = gtk::Button::new();
        star.set_widget_name("home-favorite");
        star.set_valign(gtk::Align::Center);
        star.set_css_classes(&["flat", "circular"]);
        let current = favorite.clone();
        let save_ui = ui.clone();
        star.connect_clicked(move |button| {
            if button.get_sensitive()
                && !save_ui.saving()
                && save_ui.send(Intent::Favorite(id, !current.get()))
            {
                button.set_sensitive(false);
            }
        });
        actions.append(&star);

        let footer = gtk::Box::new(Vertical, 6);
        footer.add_css_class("vs-app-foot");
        root.append(&footer);
        let controls = gtk::Box::new(Horizontal, 8);
        footer.append(&controls);
        let drawer = gtk::Box::new(Vertical, 9);
        drawer.set_css_classes(&["vs-wash", "vs-drawer"]);
        let sources = disclosure(ui.tr.tr("Sources"), &drawer, Some("view-list-symbolic"));
        sources.set_widget_name("home-sources");
        sources.set_tooltip_text(Some(ui.tr.tr("Last readings, identities and sources")));
        sources.add_css_class("flat");
        sources.add_css_class("vs-accent");
        controls.append(&sources);
        footer.append(&drawer);
        let identities = gtk::Box::new(Vertical, 10);
        drawer.append(&identities);
        let report = wrapping("");
        report.set_widget_name("home-report");
        report.set_selectable(true);
        report.add_css_class("caption");
        report.set_margin_top(8);
        let expander = gtk::Expander::new(Some(ui.tr.tr("Identities and sources")));
        expander.set_child(Some(&report));
        drawer.append(&expander);
        drawer.append(&lookup(ui, Some(app), None));
        Self {
            star,
            favorite,
            identities,
            sections: Vec::new(),
            report,
        }
    }

    fn update(&mut self, ui: &Ui, app: &wire::Application, editable: bool) {
        self.favorite.set(app.favorite);
        self.star.set_sensitive(editable && !ui.saving());
        let icon = if app.favorite {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        };
        if self.star.icon_name().as_deref() != Some(icon) {
            self.star.set_icon_name(icon);
            let tip = if app.favorite {
                self.star.add_css_class("vs-favorite");
                ui.tr.tr("Remove from favorites")
            } else {
                self.star.remove_css_class("vs-favorite");
                ui.tr.tr("Add to favorites")
            };
            self.star.set_tooltip_text(Some(tip));
            accessible_label(&self.star, tip);
        }

        for section in self
            .sections
            .drain(app.members.len().min(self.sections.len())..)
        {
            self.identities.remove(&section.root);
        }
        for (index, member) in app.members.iter().enumerate() {
            if index == self.sections.len() {
                let section = Source::new(ui.tr);
                self.identities.append(&section.root);
                self.sections.push(section);
            }
            self.sections[index].update(ui.tr, index + 1, member);
        }
        show(&self.report, &app.details);
    }
}

struct Source {
    root: gtk::Box,
    identity: gtk::Label,
    criteria: gtk::Label,
    readings: gtk::Label,
    saved: gtk::Label,
}

impl Source {
    fn new(tr: Lang) -> Self {
        let root = gtk::Box::new(Vertical, 6);
        let identity = wrapping("");
        identity.set_selectable(true);
        identity.add_css_class("heading");
        root.append(&identity);
        let grid = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(3)
            .column_spacing(4)
            .row_spacing(4)
            .build();
        root.append(&grid);
        let field = |title: &str, icon: &str| {
            let (panel, _) = section(title, icon);
            panel.set_size_request(220, -1);
            let text = wrapping("");
            text.set_max_width_chars(27);
            text.set_selectable(true);
            panel.append(&text);
            let child = gtk::FlowBoxChild::new();
            child.set_child(Some(&panel));
            child.set_focusable(false);
            grid.insert(&child, -1);
            text
        };
        let criteria = field(tr.tr("Identity criteria"), "system-search-symbolic");
        let readings = field(tr.tr("Last readings"), "document-open-recent-symbolic");
        let saved = field(tr.tr("Saved settings"), "document-save-symbolic");
        Self {
            root,
            identity,
            criteria,
            readings,
            saved,
        }
    }

    fn update(&self, tr: Lang, number: usize, member: &wire::Member) {
        show(
            &self.identity,
            &tr.fmt(
                "Identity #{number}  ·  {label}",
                &[("number", &number), ("label", &member.label)],
            ),
        );
        show(&self.criteria, &member.criteria_text);
        show(&self.readings, &member.last_readings);
        show(&self.saved, &member.saved_text);
    }
}
