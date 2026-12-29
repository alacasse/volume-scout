use super::Lang;
use crate::model::{App, Snapshot};
use volume_scout_core::{Inheritance, Playback, ProfileStatus, SavedProfile};
use volume_scout_observer::{Connections, Coverage, Destination, LinkState, NodeKind};

impl Lang {
    pub(super) fn link_state(self, state: LinkState) -> &'static str {
        match state {
            LinkState::Unknown => self.tr("State unknown", "État inconnu"),
            LinkState::Error => self.tr("Error", "Erreur"),
            LinkState::Unlinked => self.tr("Unlinked", "Déliée"),
            LinkState::Init => self.tr("Initializing", "Initialisation"),
            LinkState::Negotiating => self.tr("Negotiating", "Négociation"),
            LinkState::Allocating => self.tr("Allocating", "Allocation"),
            LinkState::Paused => self.tr("Paused", "En pause"),
            LinkState::Active => self.tr("Active", "Active"),
        }
    }

    pub(super) fn destination(self, destination: &Destination) -> String {
        let kind = match destination.node.kind {
            NodeKind::Sink => self.tr("Logical output", "Sortie logique"),
            NodeKind::Intermediate => self.tr("Intermediate", "Intermédiaire"),
            NodeKind::Playback => self.tr("Playback node", "Nœud de lecture"),
            NodeKind::Unknown => self.tr("Unknown type", "Type inconnu"),
        };
        let name = destination
            .node
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(self.tr("Unnamed", "Sans nom"));
        format!("{kind} · {}", name.replace(char::is_control, " "))
    }

    /// Direct links only. Coverage describes the graph, never audibility.
    pub fn connections(self, value: Option<&Connections>) -> String {
        let Some(value) = value else {
            return self.tr("Links unknown", "Liaisons inconnues").into();
        };
        let mut parts = Vec::new();
        match value.coverage {
            Coverage::Lost => return self.tr("Links unknown", "Liaisons inconnues").into(),
            Coverage::Discovering => {
                parts.push(self.tr("Finding links…", "Recherche des liaisons…").into())
            }
            Coverage::Partial => parts.push(self.tr("Partial view", "Vue partielle").into()),
            Coverage::Ready if value.destinations.is_empty() => {
                return self.tr("No visible links", "Aucune liaison visible").into();
            }
            Coverage::Ready => {}
        }
        // Keep the state visible even when the first name is ellipsized.
        let mut states = value
            .destinations
            .iter()
            .flat_map(|dest| dest.links.iter().map(|link| link.state));
        if let Some(state) = states.next() {
            if states.any(|other| other != state) {
                parts.push(self.tr("Mixed states", "États différents").into());
            } else if state != LinkState::Active {
                parts.push(self.link_state(state).into());
            }
        }
        if value.destinations.len() > 1 {
            parts.push(format!("{} destinations", value.destinations.len()));
        }
        parts.extend(value.destinations.iter().map(|dest| self.destination(dest)));
        parts.join(" · ")
    }

    pub fn connection_details(self, number: u64, value: Option<&Connections>) -> String {
        let mut lines = vec![format!(
            "{} #{number} · {}",
            self.tr("Playback", "Lecture"),
            self.tr("Direct links", "Liaisons directes")
        )];
        let Some(value) =
            value.filter(|v| v.coverage != Coverage::Lost && !v.destinations.is_empty())
        else {
            lines.push(self.connections(value));
            return lines.join("\n");
        };
        if value.coverage != Coverage::Ready {
            lines.push(self.tr("Incomplete view", "Vue incomplète").into());
        }
        let channel = |label: &Option<String>| {
            label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("?")
                .replace(char::is_control, " ")
        };
        for (i, dest) in value.destinations.iter().enumerate() {
            // List each incarnation, even when two labels are identical.
            let title = self.destination(dest);
            lines.push(if value.destinations.len() > 1 {
                format!("{}. {title}", i + 1)
            } else {
                title
            });
            for link in &dest.links {
                lines.push(format!(
                    "  {} → {}   ·   {}",
                    channel(&link.output.channel),
                    channel(&link.input.channel),
                    self.link_state(link.state)
                ));
            }
        }
        lines.join("\n")
    }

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
            .map(|&n| self.exact_level(n))
            .collect::<Vec<_>>()
            .join(" · ");
        format!("{}  {values}", self.tr("Channels", "Canaux"))
    }

    pub(crate) fn exact_level(self, value: f64) -> String {
        value.to_string().replace('.', self.tr(".", ","))
    }

    pub(crate) fn exact_factor(self, value: Option<f64>) -> String {
        match value {
            Some(v) => format!("{}×", self.exact_level(v)),
            None => self.level(None),
        }
    }

    fn reading(self, p: &Playback) -> String {
        format!(
            "#{}   {} {}   ·   {}",
            p.id.0,
            self.tr("Gain", "Gain"),
            p.gain
                .map_or_else(|| self.level(None), |v| self.exact_level(v)),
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
                    "{} {}× · {}",
                    self.tr("Requested gain", "Gain souhaité"),
                    self.level(Some(gain)),
                    self.not_applied()
                ));
            }
            blocks.push(lines.join("\n"));
        }
        let mut prefs = vec![if app.protection.enabled {
            format!(
                "{} · {}",
                self.tr("Protection requested", "Protection demandée"),
                self.suspension(snapshot.suspended)
            )
        } else {
            self.tr("Protection not requested", "Protection non demandée")
                .to_owned()
        }];
        if !app.protection.enabled
            && let Some(gain) = app.protection.custom_gain
        {
            prefs.push(format!(
                "{} {}× · {}",
                self.tr("Custom gain", "Gain personnalisé"),
                self.level(Some(gain)),
                self.not_applied()
            ));
        }
        blocks.push(prefs.join("\n"));
        blocks.join("\n\n")
    }
}
