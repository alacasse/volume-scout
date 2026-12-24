//! Read-only view of the catalog's last complete, filtered profile scan.
use super::{SendCommand, clamp};
use crate::{
    backend::{Command, Update},
    i18n::Lang,
    model::App,
};
use gtk4::{
    Box, Button, Label, Orientation, PolicyType, ScrolledWindow, SearchEntry, pango::WrapMode,
    prelude::*,
};
use std::{cell::RefCell, rc::Rc};
use volume_scout_core::{IdentityId, ProfileKey, ProfileScope, SavedProfile};

pub(super) struct Profiles {
    pub(super) root: Box,
    lang: Lang,
    search: SearchEntry,
    refresh: Button,
    status: Label,
    results: Rc<Results>,
    previous: Option<Vec<(SavedProfile, Option<IdentityId>)>>,
}

struct Results {
    list: Box,
    empty: Label,
    rows: RefCell<Vec<(String, Box)>>,
}

impl Results {
    fn filter(&self, lang: Lang, query: &str) {
        let query = query.trim().to_lowercase();
        let rows = self.rows.borrow();
        let mut found = false;
        for (key, row) in rows.iter() {
            let matches = key.contains(&query);
            row.set_visible(matches);
            found |= matches;
        }
        self.empty.set_visible(!found);
        if !found {
            self.empty.set_label(if rows.is_empty() {
                lang.tr("No visible profiles", "Aucun profil visible")
            } else {
                lang.tr("No matching profiles", "Aucun profil correspondant")
            });
        }
    }
}

impl Profiles {
    pub(super) fn new(lang: Lang, send: SendCommand) -> Self {
        let root = Box::new(Orientation::Vertical, 12);
        let controls = Box::new(Orientation::Horizontal, 8);
        controls.set_margin_top(16);
        controls.set_margin_start(16);
        controls.set_margin_end(16);
        let search = SearchEntry::new();
        search.set_hexpand(true);
        search.set_placeholder_text(Some(lang.tr("Search profiles", "Rechercher un profil")));
        let refresh = Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some(lang.refresh()));
        refresh.set_sensitive(false);
        refresh.connect_clicked(move |button| {
            button.set_sensitive(false);
            send(Command::Refresh);
        });
        controls.append(&search);
        controls.append(&refresh);
        root.append(&clamp(&controls));

        let status = label("");
        status.set_margin_start(16);
        status.set_margin_end(16);
        status.add_css_class("caption");
        let caption = Box::new(Orientation::Vertical, 0);
        caption.append(&status);
        root.append(&clamp(&caption));

        let list = Box::new(Orientation::Vertical, 12);
        list.set_margin_start(16);
        list.set_margin_end(16);
        list.set_margin_bottom(16);
        list.set_margin_top(4);
        let empty = label("");
        empty.set_margin_top(24);
        empty.set_xalign(0.5);
        empty.add_css_class("dim-label");
        list.append(&empty);
        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vexpand(true)
            .child(&clamp(&list))
            .build();
        root.append(&scroll);
        let results = Rc::new(Results {
            list,
            empty,
            rows: RefCell::new(Vec::new()),
        });
        let target = results.clone();
        let position = scroll.vadjustment();
        search.connect_search_changed(move |entry| {
            target.filter(lang, &entry.text());
            position.set_value(0.);
        });
        search.connect_stop_search(|entry| entry.set_text(""));
        Self {
            root,
            lang,
            search,
            refresh,
            status,
            results,
            previous: None,
        }
    }

    pub(super) fn update(&mut self, update: &Update) {
        let lang = self.lang;
        let data = &update.snapshot;
        self.refresh.set_sensitive(!update.scanning);
        let freshness = lang.freshness(data.freshness);
        let status = if update.scanning {
            format!("{} · {freshness}", lang.tr("Refreshing…", "Actualisation…"))
        } else {
            freshness.to_owned()
        };
        if self.status.text() != status {
            self.status.set_label(&status);
        }

        // Playback updates and scan failures leave the search and scroll position intact.
        if self.previous.as_ref() == Some(&data.profiles) {
            return;
        }
        let mut rows = self.results.rows.borrow_mut();
        for (_, row) in rows.drain(..) {
            self.results.list.remove(&row);
        }
        for (profile, owner) in &data.profiles {
            let key = typed_key(&profile.key);
            let source = attribution(lang, profile, *owner, &data.apps);
            let row = card(lang, &key, profile, &source);
            self.results.list.append(&row);
            rows.push((key.to_lowercase(), row));
        }
        drop(rows);
        self.previous = Some(data.profiles.clone());
        self.results.filter(lang, &self.search.text());
    }
}

fn label(text: &str) -> Label {
    Label::builder()
        .label(text)
        .xalign(0.)
        .wrap(true)
        .wrap_mode(WrapMode::WordChar)
        .build()
}

fn typed_key(key: &ProfileKey) -> String {
    match key {
        ProfileKey::AppId(value) => format!("application.id:{value}"),
        ProfileKey::AppName(value) => format!("application.name:{value}"),
        ProfileKey::MediaName(value) => format!("media.name:{value}"),
        ProfileKey::MediaRole(value) => format!("media.role:{value}"),
        ProfileKey::NodeName(value) => format!("node.name:{value}"),
        ProfileKey::SharedNotification => "media.role:Notification".into(),
    }
}

fn attribution(
    lang: Lang,
    profile: &SavedProfile,
    owner: Option<IdentityId>,
    apps: &[App],
) -> String {
    if profile.scope == Some(ProfileScope::Shared) || profile.key == ProfileKey::SharedNotification
    {
        lang.tr("Shared · Sender unknown", "Partagé · Origine inconnue")
            .into()
    } else if let Some(id) = owner {
        let linked = lang.tr("Linked profile", "Profil associé");
        match apps
            .iter()
            .find(|app| app.members.iter().any(|m| m.identity.id == id))
        {
            Some(app) if !app.label.trim().is_empty() => format!("{linked} · {}", app.label),
            _ => linked.to_owned(),
        }
    } else {
        lang.tr("Unattributed profile", "Profil non attribué")
            .into()
    }
}

fn card(lang: Lang, key: &str, profile: &SavedProfile, source: &str) -> Box {
    let row = Box::new(Orientation::Vertical, 0);
    row.add_css_class("card");
    let body = Box::new(Orientation::Vertical, 4);
    body.set_margin_top(12);
    body.set_margin_bottom(12);
    body.set_margin_start(16);
    body.set_margin_end(16);
    let source = label(source);
    source.set_selectable(true);
    source.add_css_class("caption");
    source.add_css_class("dim-label");
    body.append(&source);
    let title = label(key);
    title.set_selectable(true);
    title.add_css_class("heading");
    body.append(&title);
    let levels = label(&lang.saved_levels(profile));
    levels.set_selectable(true);
    body.append(&levels);
    let detail = label(&lang.channels(profile.channels.as_deref()));
    detail.set_selectable(true);
    detail.add_css_class("caption");
    body.append(&detail);
    row.append(&body);
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use Lang::{En, Fr};

    #[test]
    fn typed_keys_preserve_scope_and_do_not_infer_ownership() {
        let mut profile = SavedProfile {
            key: ProfileKey::SharedNotification,
            scope: Some(ProfileScope::Shared),
            gain: Some(0.0),
            mute: None,
            channels: Some(vec![0.25, 1.0]),
        };
        assert_eq!(typed_key(&profile.key), "media.role:Notification");
        assert_eq!(
            attribution(Fr, &profile, Some(IdentityId(1)), &[]),
            "Partagé · Origine inconnue"
        );
        assert_eq!(En.saved_levels(&profile), "Saved gain 0   ·   Mute unknown");
        assert_eq!(Fr.channels(profile.channels.as_deref()), "Canaux  0,25 · 1");
        assert_eq!(
            typed_key(&ProfileKey::MediaRole("Music".into())),
            "media.role:Music"
        );
        profile.key = ProfileKey::MediaName("Radio".into());
        profile.scope = None;
        profile.gain = None;
        profile.mute = Some(false);
        assert_eq!(typed_key(&profile.key), "media.name:Radio");
        assert_eq!(
            typed_key(&ProfileKey::NodeName("Radio".into())),
            "node.name:Radio"
        );
        assert_eq!(attribution(En, &profile, None, &[]), "Unattributed profile");
        assert_eq!(
            attribution(En, &profile, Some(IdentityId(1)), &[]),
            "Linked profile"
        );
        let catalog = volume_scout_core::Catalog::new([(IdentityId(3), "Station".into())]).unwrap();
        let snapshot = crate::model::Snapshot::from(&catalog);
        assert_eq!(
            attribution(Fr, &profile, Some(IdentityId(3)), &snapshot.apps),
            "Profil associé · Station"
        );
        assert_eq!(
            attribution(Fr, &profile, Some(IdentityId(1)), &snapshot.apps),
            "Profil associé"
        );
        assert_eq!(
            Fr.saved_levels(&profile),
            "Gain mémorisé inconnu   ·   Sourdine désactivée"
        );
    }
}
