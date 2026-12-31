//! App IDs own disclosure state and actions, even while a filter hides a card.
use super::{Columns, Comparison, disclosure, matches, show, sources::Sources, wrapping};
use crate::{Intent, Journal, Ui, common::accessible_label, wire};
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

    pub(super) fn update(
        &mut self,
        frame: &Rc<wire::Update>,
        show_all: bool,
        query: &str,
        filter: &gtk::ToggleButton,
    ) {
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
        self.unattributed.readings(None, unknown, group);

        let present: HashSet<_> = data.apps.iter().map(|app| app.id).collect();
        self.rows.retain(|id, card| {
            let keep = present.contains(id);
            if !keep {
                // Move focus before GTK tries to select the next card's
                // summary while the previous focus widget is being removed.
                if card.root.is_mapped() && card.root.focus_child().is_some() {
                    filter.grab_focus();
                }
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
            card.update(&self.ui, app, frame);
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
        status.set_selectable(true);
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
        differences.set_widget_name("home-differences");
        differences.set_selectable(true);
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

    fn update(&mut self, ui: &Ui, app: &wire::Application, frame: &wire::Update) {
        if let Some(controls) = &mut self.controls {
            controls.update(ui, app, frame);
        }
        for style in ["vs-amber", "vs-pill"] {
            if app.open.is_none() {
                self.status.add_css_class(style);
            } else {
                self.status.remove_css_class(style);
            }
        }
        self.readings(
            Some(app),
            app.open.as_deref().unwrap_or_default(),
            &app.group,
        );
    }

    fn readings(
        &self,
        owner: Option<&wire::Application>,
        playbacks: &[wire::Playback],
        group: &wire::Group,
    ) {
        show(&self.status, &group.summary);
        show(&self.differences, &group.differences);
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
    sources: Sources,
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
        Self {
            star,
            favorite,
            sources: Sources::new(ui, app, &drawer),
        }
    }

    fn update(&mut self, ui: &Ui, app: &wire::Application, frame: &wire::Update) {
        self.favorite.set(app.favorite);
        self.star.set_sensitive(frame.editable && !ui.saving());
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

        self.sources.update(ui.tr, app, frame);
    }
}
