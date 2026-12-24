use super::Lang;
use crate::model::{App, Snapshot};
use volume_scout_core::{
    HistoryKey, Inheritance, Playback, ProfileKey, ProfileStatus, SavedProfile,
};

impl Lang {
    fn mute(self, mute: Option<bool>) -> &'static str {
        match mute {
            Some(true) => self.tr("Muted", "Sourdine activée"),
            Some(false) => self.tr("Unmuted", "Sourdine désactivée"),
            None => self.tr("Mute unknown", "Sourdine inconnue"),
        }
    }

    fn channels(self, channels: Option<&[f64]>) -> String {
        let Some(channels) = channels else {
            return self.tr("Channels unknown", "Canaux inconnus").into();
        };
        let values = channels
            .iter()
            .map(|&n| self.level(Some(n)))
            .collect::<Vec<_>>()
            .join(" · ");
        format!("{}  {values}", self.tr("Channels", "Canaux"))
    }

    fn reading(self, p: &Playback) -> String {
        format!(
            "#{}   {} {}   ·   {}",
            p.id.0,
            self.tr("Gain", "Gain"),
            self.level(p.gain),
            self.mute(p.mute)
        )
    }

    pub fn playbacks(self, open: &[Playback], app: Option<&App>) -> String {
        open.iter()
            .map(|p| {
                let index = app.filter(|a| a.members.len() > 1).and_then(|a| {
                    a.members
                        .iter()
                        .position(|m| Some(m.identity.id) == p.identity)
                });
                let label = index.map_or_else(String::new, |index| {
                    format!("   ·   {} #{}", self.tr("Identity", "Identité"), index + 1)
                });
                format!(
                    "{} {}{label}\n{}",
                    self.tr("Playback", "Lecture"),
                    self.reading(p),
                    self.channels(p.channels.as_deref())
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn freshness(self, status: ProfileStatus) -> &'static str {
        match status {
            ProfileStatus::Unknown => {
                self.tr("No complete scan", "Aucune lecture complète du fichier")
            }
            ProfileStatus::Stale => self.tr("Outdated scan", "Données périmées"),
            ProfileStatus::Current => {
                self.tr("Last complete scan", "Dernière lecture complète du fichier")
            }
        }
    }

    fn saved(self, p: &SavedProfile) -> String {
        format!(
            "{} {}   ·   {}\n{}",
            self.tr("Saved gain", "Gain mémorisé"),
            self.level(p.gain),
            self.mute(p.mute),
            self.channels(p.channels.as_deref())
        )
    }

    pub fn summary(self, open: Option<&[Playback]>) -> String {
        match open {
            None => self.tr("Activity unknown", "Activité inconnue").into(),
            Some([]) => self.tr("Inactive", "Inactive").into(),
            Some([p]) => format!("{}   ·   {}", self.count(1), self.reading(p)),
            Some(many) => {
                let readings = many
                    .iter()
                    .map(|p| self.reading(p))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("{}   ·   {readings}", self.count(many.len()))
            }
        }
    }

    pub fn app_summary(self, app: &App, snapshot: &Snapshot) -> String {
        let mut summary = self.summary(app.open.as_deref());
        if matches!(app.open.as_deref(), Some([])) {
            for (profile, owner) in &snapshot.profiles {
                if let Some(id) = owner
                    && let Some(index) = app.members.iter().position(|m| m.identity.id == *id)
                {
                    summary.push_str(&format!(
                        "   ·   {} {} ({} #{})   ·   {}",
                        self.tr("Saved gain", "Gain mémorisé"),
                        self.level(profile.gain),
                        self.tr("identity", "identité"),
                        index + 1,
                        self.freshness(snapshot.freshness)
                    ));
                }
            }
        }
        summary
    }

    pub fn details(self, app: &App, snapshot: &Snapshot) -> String {
        let mut blocks = Vec::new();
        if let Some(open) = &app.open
            && !open.is_empty()
        {
            blocks.push(self.playbacks(open, Some(app)));
        }
        for (index, member) in app.members.iter().enumerate() {
            let id = member.identity.id;
            let mut lines = vec![format!(
                "{} #{}   ·   {}",
                self.tr("Identity", "Identité"),
                index + 1,
                member.identity.label
            )];
            if let Some(criteria) = &member.criteria {
                let props = criteria.properties();
                let fields = [
                    ("app_id", props.app_id),
                    ("name", props.name),
                    ("binary", props.binary),
                ]
                .into_iter()
                .filter_map(|(key, value)| value.map(|v| format!("{key}={v:?}")))
                .collect::<Vec<_>>();
                lines.push(fields.join("   ·   "));
            }
            if let Some(p) = &member.last {
                lines.push(format!(
                    "{}   ·   {}",
                    self.tr("Last live reading", "Dernière mesure en direct"),
                    self.reading(p)
                ));
                lines.push(self.channels(p.channels.as_deref()));
            } else {
                lines.push(
                    self.tr("No live reading yet", "Aucune mesure en direct")
                        .into(),
                );
            }
            for (profile, owner) in &snapshot.profiles {
                if *owner == Some(id) {
                    lines.push(format!(
                        "{}   ·   {}",
                        self.freshness(snapshot.freshness),
                        self.saved(profile)
                    ));
                }
            }
            if member.identity.inheritance == Inheritance::Exclude {
                lines.push(
                    self.tr("Excluded from protection", "Exclue de la protection")
                        .into(),
                );
            } else if let Some(gain) = app.protection.requested_gain(member.identity.inheritance) {
                lines.push(format!(
                    "{} {}",
                    self.tr("Requested gain", "Gain souhaité"),
                    self.level(Some(gain))
                ));
            }
            blocks.push(lines.join("\n"));
        }
        let mut prefs = vec![
            if app.protection.enabled {
                self.choices(snapshot.suspended)
            } else {
                self.tr("Protection not requested", "Protection non demandée")
            }
            .to_owned(),
        ];
        if !app.protection.enabled
            && let Some(gain) = app.protection.custom_gain
        {
            prefs.push(format!(
                "{} {}",
                self.tr("Custom preference", "Préférence personnalisée"),
                self.level(Some(gain))
            ));
        }
        blocks.push(prefs.join("\n"));
        blocks.join("\n\n")
    }

    pub fn profiles(self, snapshot: &Snapshot) -> String {
        let mut blocks = vec![self.freshness(snapshot.freshness).into(), self.tr("A profile may be shared. Its key alone cannot identify the application.", "Un profil peut être partagé. Sa clé seule ne permet pas d’identifier l’application.").into()];
        if snapshot.profiles.is_empty() {
            blocks.push(
                self.tr("No visible profiles.", "Aucun profil visible.")
                    .into(),
            );
        }
        for (p, _) in &snapshot.profiles {
            let key = match &p.key {
                ProfileKey::AppId(id) => format!("application.id:{id}"),
                ProfileKey::AppName(name) => format!("application.name:{name}"),
                ProfileKey::MediaName(name) => format!("media.name:{name}"),
                ProfileKey::MediaRole(role) => format!("media.role:{role}"),
                ProfileKey::NodeName(name) => format!("node.name:{name}"),
                ProfileKey::SharedNotification => self
                    .tr("Shared notifications", "Notifications partagées")
                    .into(),
            };
            blocks.push(format!("{key}\n{}", self.saved(p)));
        }
        blocks.join("\n\n")
    }

    pub fn history(self, snapshot: &Snapshot) -> String {
        let mut blocks = vec![
            self.tr(
                "Imported history · Origin unknown",
                "Historique importé · Origine inconnue",
            )
            .to_owned(),
        ];
        if snapshot.history.is_empty() {
            blocks.push(
                self.tr("No visible history.", "Aucun historique visible.")
                    .into(),
            );
        }
        for item in &snapshot.history {
            let key = match &item.key {
                HistoryKey::AppId(id, _) => format!("application.id:{id}"),
                HistoryKey::AppName(name) => format!("application.name:{name}"),
            };
            blocks.push(format!(
                "{}   ·   {key}\n{} {}   ·   {}",
                item.title,
                self.tr("Historical gain", "Gain historique"),
                self.level(item.gain),
                self.mute(item.mute)
            ));
        }
        blocks.join("\n\n")
    }
}
