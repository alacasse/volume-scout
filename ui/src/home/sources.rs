//! Sources retain their widgets across updates and changes of width.
mod report;

use super::{lookup, section, show, wrapping};
use crate::{Ui, common::text_width, i18n::Lang, profiles, wire::*};
use gtk::{
    Orientation::{Horizontal, Vertical},
    prelude::*,
};
use report::Report;
use std::{cell::RefCell, rc::Rc};

pub(super) struct Sources {
    groups: gtk::Box,
    actions: gtk::Box,
    sections: Vec<Source>,
    report: Rc<Report>,
}

impl Sources {
    pub(super) fn new(ui: &Ui, app: &Application, drawer: &gtk::Box) -> Self {
        let groups = gtk::Box::new(Vertical, 12);
        drawer.append(&groups);
        let actions = gtk::Box::new(Vertical, 8);
        let search = lookup(ui, Some(app), None);
        search.set_hexpand(true);
        actions.append(&search);
        let report = Report::new(ui.tr, &actions);
        drawer.append(&actions);
        observe_width(&actions);
        Self {
            groups,
            actions,
            sections: Vec::new(),
            report,
        }
    }

    pub(super) fn update(&mut self, tr: Lang, app: &Application, frame: &Update) {
        self.report.update(&app.details);
        let mut previous = std::mem::take(&mut self.sections);
        for (index, member) in app.members.iter().enumerate() {
            let mut source = if let Some(i) = previous.iter().position(|s| s.id == member.id) {
                previous.swap_remove(i)
            } else {
                let source = Source::new(tr, member.id, &self.actions);
                self.groups.append(&source.root);
                source
            };
            self.groups
                .reorder_child_after(&source.root, self.sections.last().map(|s| &s.root));
            source.update(tr, index + 1, member, app, frame);
            self.sections.push(source);
        }
        for old in previous {
            self.groups.remove(&old.root);
        }
    }
}

// Measure the viewport and current font. A long key must wrap inside a
// card, never determine when all three cards fit on the same line.
fn observe_width(actions: &gtk::Box) {
    let listeners = Rc::new(RefCell::new(Vec::new()));
    let active = listeners.clone();
    actions.connect_map(move |actions| {
        let Some(scroll) = actions
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        else {
            return;
        };
        let page = scroll.hadjustment();
        let weak = actions.downgrade();
        let resize = move |page: &gtk::Adjustment| {
            if let Some(actions) = weak.upgrade() {
                let wide = page.page_size()
                    >= f64::from(70 + 3 * text_width(&actions, "00000000000000000000000"));
                actions.set_orientation(if wide { Horizontal } else { Vertical });
            }
        };
        resize(&page);
        let mut handlers = active.borrow_mut();
        handlers.push((
            page.clone().upcast::<glib::Object>(),
            page.connect_page_size_notify({
                let resize = resize.clone();
                move |page| {
                    let resize = resize.clone();
                    let page = page.clone();
                    glib::idle_add_local_once(move || resize(&page));
                }
            }),
        ));
        for key in ["gtk-font-name", "gtk-xft-dpi"] {
            let settings = actions.settings();
            let resize = resize.clone();
            let page = page.clone();
            let id = settings.connect_notify_local(Some(key), move |_, _| {
                let resize = resize.clone();
                let page = page.clone();
                glib::idle_add_local_once(move || resize(&page));
            });
            handlers.push((settings.upcast(), id));
        }
    });
    actions.connect_unmap(move |_| {
        for (obj, id) in listeners.take() {
            obj.disconnect(id);
        }
    });
}

fn value(parent: &gtk::Box, name: &str) -> gtk::Label {
    let label = wrapping("");
    label.set_widget_name(name);
    label.set_selectable(true);
    parent.append(&label);
    label
}

struct Field {
    root: gtk::Box,
    value: gtk::Label,
}

impl Field {
    fn new(parent: &gtk::Box, title: &str, name: &str) -> Self {
        let root = gtk::Box::new(Vertical, 1);
        let caption = wrapping(title);
        caption.set_css_classes(&["caption", "vs-muted"]);
        root.append(&caption);
        let value = value(&root, name);
        value.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
            caption.upcast_ref()
        ])]);
        parent.append(&root);
        Self { root, value }
    }

    fn set(&self, text: Option<&str>) {
        self.root.set_visible(text.is_some());
        show(&self.value, text.unwrap_or_default());
    }
}

fn pair(parent: &gtk::Box) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 10);
    row.set_homogeneous(true);
    parent.append(&row);
    row
}

struct Source {
    id: IdentityId,
    root: gtk::Box,
    title: gtk::Label,
    label: Field,
    no_criteria: gtk::Label,
    name: Field,
    binary: Field,
    identifier: Field,
    openings: Field,
    readings: Readings,
    saved: gtk::Box,
    profiles: Vec<Saved>,
    empty: gtk::Label,
    scan: gtk::Label,
}

impl Source {
    fn new(tr: Lang, id: IdentityId, actions: &gtk::Box) -> Self {
        let root = gtk::Box::new(Vertical, 9);
        root.add_css_class("vs-source-group");
        actions
            .bind_property("orientation", &root, "orientation")
            .sync_create()
            .build();
        root.connect_orientation_notify(|root| {
            root.set_homogeneous(root.orientation() == Horizontal)
        });
        root.set_homogeneous(actions.orientation() == Horizontal);
        let (identity, title) = section("", "system-search-symbolic");
        title.set_selectable(true);
        root.append(&identity);
        let label = Field::new(&identity, tr.tr("Identity label"), "source-label");
        let no_criteria = value(&identity, "source-no-criteria");
        let name = Field::new(&identity, tr.tr("Name"), "source-name");
        let binary = Field::new(&identity, tr.tr("Binary"), "source-binary");
        let identifier = Field::new(&identity, tr.tr("Identifier"), "source-identifier");
        let openings = Field::new(&identity, tr.tr("Open playbacks"), "source-openings");
        let readings = Readings::new(tr, &root);
        let (settings, _) = section(tr.tr("Saved settings"), "document-save-symbolic");
        root.append(&settings);
        let saved = gtk::Box::new(Vertical, 9);
        settings.append(&saved);
        let empty = value(&settings, "source-empty");
        let scan = value(&settings, "source-scan");
        scan.add_css_class("vs-muted");
        Self {
            id,
            root,
            title,
            label,
            no_criteria,
            name,
            binary,
            identifier,
            openings,
            readings,
            saved,
            profiles: Vec::new(),
            empty,
            scan,
        }
    }

    fn update(
        &mut self,
        tr: Lang,
        number: usize,
        member: &Member,
        app: &Application,
        frame: &Update,
    ) {
        self.root
            .set_widget_name(&format!("source-identity-{number}"));
        show(
            &self.title,
            &tr.fmt("Identity #{number}", &[("number", &number)]),
        );
        let criteria = member.criteria.as_ref();
        let name = criteria.and_then(|c| c.name.as_deref());
        let distinct = !criteria.is_some_and(|c| {
            [c.name.as_deref(), c.app_id.as_deref(), c.binary.as_deref()]
                .contains(&Some(member.label.as_str()))
        });
        self.label.set(distinct.then_some(&member.label));
        show(
            &self.no_criteria,
            if criteria.is_none() {
                tr.tr("No criteria available")
            } else {
                ""
            },
        );
        self.name.set(name);
        self.binary.set(criteria.and_then(|c| c.binary.as_deref()));
        self.identifier
            .set(criteria.and_then(|c| c.app_id.as_deref()));
        let ids = app
            .open
            .iter()
            .flatten()
            .filter(|p| p.identity == Some(self.id))
            .map(|p| tr.fmt("#{number}", &[("number", &p.id)]))
            .collect::<Vec<_>>();
        self.openings.set(
            (app.members.len() > 1 && !ids.is_empty())
                .then(|| ids.join(" · "))
                .as_deref(),
        );
        self.readings.update(tr, member, app, &frame.snapshot);
        let mut previous = std::mem::take(&mut self.profiles);
        for profile in profiles::visible(frame)
            .iter()
            .filter(|p| p.identity == Some(self.id))
        {
            let row = if let Some(i) = previous.iter().position(|r| r.key == profile.key) {
                previous.swap_remove(i)
            } else {
                Saved::new(tr, &self.saved, &profile.key)
            };
            self.saved
                .reorder_child_after(&row.root, self.profiles.last().map(|r| &r.root));
            row.gain.set(Some(&profile.values[0]));
            row.mute.set(Some(&profile.values[1]));
            row.levels.set(Some(&profile.values[2]));
            self.profiles.push(row);
        }
        for old in previous {
            self.saved.remove(&old.root);
        }
        let known = !frame.history_failed && frame.snapshot.freshness != Freshness::Unknown;
        self.saved.set_visible(!self.profiles.is_empty());
        show(
            &self.empty,
            if known && self.profiles.is_empty() {
                tr.tr("No linked saved profile")
            } else {
                ""
            },
        );
        show(
            &self.scan,
            if frame.history_failed {
                tr.tr("Settings hidden because history could not be read.")
            } else {
                match frame.snapshot.freshness {
                    Freshness::Current => tr.tr("Last complete scan"),
                    Freshness::Unknown => tr.tr("No complete scan"),
                    Freshness::Stale => tr.tr("Outdated · Last complete scan"),
                }
            },
        );
    }
}

struct Saved {
    root: gtk::Box,
    key: String,
    gain: Field,
    mute: Field,
    levels: Field,
}

impl Saved {
    fn new(tr: Lang, parent: &gtk::Box, key: &str) -> Self {
        let root = gtk::Box::new(Vertical, 5);
        show(&value(&root, "source-key"), key);
        let values = pair(&root);
        let gain = Field::new(&values, tr.tr("Gain"), "source-saved-gain");
        let mute = Field::new(&values, tr.tr("Mute"), "source-saved-mute");
        let levels = Field::new(&root, tr.tr("Levels"), "source-levels");
        parent.append(&root);
        Self {
            root,
            key: key.into(),
            gain,
            mute,
            levels,
        }
    }
}

struct Readings {
    origin: gtk::Label,
    gain: Field,
    ceiling: Field,
    gain_origin: gtk::Label,
    ceiling_origin: gtk::Label,
    extra: gtk::Box,
    mute: Field,
    channels: Field,
}

impl Readings {
    fn new(tr: Lang, parent: &gtk::Box) -> Self {
        let (root, _) = section(tr.tr("Last readings"), "document-open-recent-symbolic");
        parent.append(&root);
        let origin = value(&root, "source-origin");
        root.append(&gtk::Separator::new(Horizontal));
        let values = pair(&root);
        let gain = Field::new(&values, tr.tr("Gain"), "source-gain");
        let ceiling = Field::new(&values, tr.tr("Ceiling"), "source-ceiling");
        for field in [&gain, &ceiling] {
            field.value.add_css_class("vs-source-factor");
        }
        let gain_origin = value(&gain.root, "source-gain-origin");
        let ceiling_origin = value(&ceiling.root, "source-ceiling-origin");
        let extra = gtk::Box::new(Vertical, 6);
        root.append(&extra);
        extra.append(&gtk::Separator::new(Horizontal));
        let fields = pair(&extra);
        let mute = Field::new(&fields, tr.tr("Mute"), "source-mute");
        let channels = Field::new(&fields, tr.tr("Channels"), "source-channels");
        Self {
            origin,
            gain,
            ceiling,
            gain_origin,
            ceiling_origin,
            extra,
            mute,
            channels,
        }
    }

    fn update(&self, tr: Lang, member: &Member, app: &Application, data: &Snapshot) {
        let last = member.last.as_ref().filter(|p| p.gain.is_some());
        let gain = last.and_then(|p| p.gain.map(|v| (p.id, v)));
        let ceiling = member.last_ceiling;
        let common = gain.zip(ceiling).filter(|(a, b)| a.0 == b.0);
        show(
            &self.origin,
            &common
                .map(|(a, _)| origin(tr, data, a.0))
                .unwrap_or_default(),
        );
        for (field, source, reading) in [
            (&self.gain, &self.gain_origin, gain),
            (&self.ceiling, &self.ceiling_origin, ceiling),
        ] {
            let amount = reading.map_or_else(
                || tr.tr("No reading").into(),
                |(_, v)| format!("{}×", tr.decimal(&v.to_string())),
            );
            field.set(Some(&amount));
            show(
                source,
                &reading
                    .filter(|_| common.is_none())
                    .map(|(id, _)| origin(tr, data, id))
                    .unwrap_or_default(),
            );
        }
        // A ceiling can be newer than the gain, even on the same opening.
        // Only Details with the same gain sample can replace its context.
        let retained = last.filter(|p| {
            !app.open.iter().flatten().any(|now| {
                (now.id, now.gain, now.mute, &now.channels) == (p.id, p.gain, p.mute, &p.channels)
            })
        });
        self.extra.set_visible(retained.is_some());
        if let Some(last) = retained {
            self.mute.set(Some(match last.mute {
                Some(true) => tr.ctx("mute", "On"),
                Some(false) => tr.ctx("mute", "Off"),
                None => tr.ctx("mute", "Unknown"),
            }));
            let levels = last.channels.as_ref().map(|c| {
                c.iter()
                    .map(|v| tr.decimal(&v.to_string()))
                    .collect::<Vec<_>>()
                    .join(" · ")
            });
            self.channels.set(Some(
                levels.as_deref().unwrap_or(tr.ctx("levels", "Unknown")),
            ));
        }
    }
}

fn origin(tr: Lang, data: &Snapshot, id: OpeningId) -> String {
    let state = match &data.unattributed {
        None => tr.tr("activity unknown"),
        Some(other)
            if other
                .iter()
                .chain(data.apps.iter().flat_map(|a| a.open.iter().flatten()))
                .any(|p| p.id == id) =>
        {
            tr.tr("open")
        }
        Some(_) => tr.tr("closed"),
    };
    tr.fmt(
        "Playback #{number} · {state}",
        &[("number", &id), ("state", &state)],
    )
}
