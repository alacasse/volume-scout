use super::Lang;
use crate::model::{App, Snapshot};
use volume_scout_core::{Inheritance, Playback, ProfileStatus, SavedProfile};

impl Lang {
    fn mute(self, mute: Option<bool>) -> &'static str {
        match mute {
            Some(true) => self.tr("Muted", "Sourdine activée"),
            Some(false) => self.tr("Unmuted", "Sourdine désactivée"),
            None => self.tr("Mute unknown", "Sourdine inconnue"),
        }
    }

    pub(crate) fn channels(self, channels: Option<&[f64]>) -> String {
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

    pub(crate) fn exact_factor(self, value: Option<f64>) -> String {
        match value {
            Some(v) => format!("{v}×").replace('.', self.tr(".", ",")),
            None => self.level(None),
        }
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
                    "{} {}   ·   {} {}{label}\n{}",
                    self.tr("Playback", "Lecture"),
                    self.reading(p),
                    self.tr("Mixing ceiling", "Plafond de mixage"),
                    self.exact_factor(p.ceiling),
                    self.channels(p.channels.as_deref())
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub(crate) fn freshness(self, status: ProfileStatus) -> &'static str {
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

    pub(crate) fn saved_levels(self, p: &SavedProfile) -> String {
        format!(
            "{} {}   ·   {}",
            self.tr("Saved gain", "Gain mémorisé"),
            self.level(p.gain),
            self.mute(p.mute)
        )
    }

    pub fn app_summary(self, app: &App, snapshot: &Snapshot) -> String {
        let mut summary = match app.open.as_deref() {
            None => return self.tr("Activity unknown", "Activité inconnue").into(),
            Some([]) => self.tr("Inactive", "Inactive").to_owned(),
            Some(open) => return self.count(open.len()),
        };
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
                    self.tr("No gain reading yet", "Aucune mesure de gain")
                        .into(),
                );
            }
            lines.push(match member.last_ceiling {
                Some((opening, value)) => format!(
                    "{}   ·   {} #{}   ·   {}",
                    self.tr("Last mixing ceiling", "Dernier plafond de mixage"),
                    self.tr("Playback", "Lecture"),
                    opening.0,
                    self.exact_factor(Some(value))
                ),
                None => self
                    .tr("No ceiling reading yet", "Aucune mesure du plafond")
                    .into(),
            });
            for (profile, owner) in &snapshot.profiles {
                if *owner == Some(id) {
                    lines.push(format!(
                        "{}   ·   {}",
                        self.freshness(snapshot.freshness),
                        self.saved_levels(profile)
                    ));
                    lines.push(self.channels(profile.channels.as_deref()));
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
}
