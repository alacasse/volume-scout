//! English source and French translation, selected from GLib's ordered locales.
pub mod diagnostics;
mod readings;

use crate::backend::{ConnectionStatus, StartError, Update};
use std::collections::BTreeMap;
use volume_scout_observer::{Connections, Port};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Fr,
}

impl Lang {
    pub fn current() -> Self {
        Self::select(gtk4::glib::language_names())
    }

    fn select(names: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        for name in names {
            match name.as_ref().split(['_', '-', '.', '@']).next() {
                Some("fr") => return Self::Fr,
                Some("en" | "C" | "POSIX") => return Self::En,
                _ => {}
            }
        }
        Self::En
    }

    pub fn tr(self, en: &'static str, fr: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::Fr => fr,
        }
    }

    pub fn count(self, n: usize) -> String {
        let noun = match self {
            Self::En if n == 1 => "playback",
            Self::En => "playbacks",
            Self::Fr if n <= 1 => "lecture",
            Self::Fr => "lectures",
        };
        format!("{n} {noun}")
    }

    pub fn level(self, value: Option<f64>) -> String {
        let Some(value) = value else {
            return self.tr("unknown", "inconnu").into();
        };
        // Never round a quiet but nonzero stream to zero.
        let s = if value == 0.0 {
            "0".into()
        } else if !(0.001..10000.0).contains(&value) {
            format!("{value:.3e}")
        } else {
            format!("{value:.4}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .into()
        };
        match self {
            Self::En => s,
            Self::Fr => s.replace('.', ","),
        }
    }
}

impl Lang {
    /// Number ports locally across the pair. Equal or missing channel names
    /// must not hide a different endpoint or reveal backend identifiers.
    pub fn history_links(self, before: &Connections, after: &Connections) -> (String, String) {
        let count = |view: &Connections| {
            view.destinations
                .iter()
                .map(|d| d.links.len())
                .sum::<usize>()
        };
        let (old, new) = (count(before), count(after));
        let value = if old == new {
            self.tr("Ports changed", "Ports modifiés").to_owned()
        } else {
            format!("{old} → {new}")
        };
        let caption = format!("{}\n{value}", self.tr("Links", "Liaisons"));
        let views = [
            (self.tr("Before", "Avant"), before),
            (self.tr("After", "Après"), after),
        ];
        (caption, self.describe_links(views))
    }

    pub fn history_resumed(self, view: &Connections) -> String {
        self.describe_links([(self.tr("Observed", "Observé"), view)])
    }

    fn describe_links<const N: usize>(self, views: [(&str, &Connections); N]) -> String {
        let mut lines = Vec::new();
        for (when, view) in views {
            lines.push(format!("{when} · {}", self.connections(Some(view))));
        }
        let mut ports = BTreeMap::new();
        let mut port = |p: &Port| {
            let next = ports.len() + 1;
            let number = ports.entry(p.id).or_insert(next);
            let channel = p
                .channel
                .as_deref()
                .unwrap_or("")
                .trim()
                .replace(char::is_control, " ");
            if channel.is_empty() {
                format!("Port {number}")
            } else {
                format!("{channel} [{number}]")
            }
        };
        for (when, view) in views {
            for destination in &view.destinations {
                lines.push(format!("{when} · {}", self.destination(destination)));
                for link in &destination.links {
                    lines.push(format!(
                        "  {} → {}  ·  {}",
                        port(&link.output),
                        port(&link.input),
                        self.link_state(link.state)
                    ));
                }
            }
        }
        lines.join("\n")
    }

    pub fn saving(self) -> &'static str {
        self.tr("Saving favorites…", "Enregistrement des favoris…")
    }

    pub fn loading(self) -> &'static str {
        self.tr(
            "Loading preferences and history…",
            "Chargement des préférences et de l’historique…",
        )
    }
    pub fn refresh(self) -> &'static str {
        self.tr("Refresh saved profiles", "Actualiser les profils mémorisés")
    }
    pub fn unattributed(self) -> &'static str {
        self.tr("Unattributed playbacks", "Lectures non attribuées")
    }
    pub fn star(self, favorite: bool) -> &'static str {
        if favorite {
            self.tr("Remove from favorites", "Retirer des favoris")
        } else {
            self.tr("Add to favorites", "Ajouter aux favoris")
        }
    }
    pub fn startup(self, error: StartError) -> &'static str {
        match error {
            StartError::Paths => self.tr("Cannot locate preferences or state files. Check HOME and the XDG directories.", "Chemins des préférences ou de l’état introuvables. Vérifiez HOME et les dossiers XDG."),
            StartError::Spawn => self.tr("Cannot start observation.", "Impossible de lancer l’observation."),
        }
    }
    pub fn status(self, status: ConnectionStatus) -> &'static str {
        match status {
            ConnectionStatus::MissingSocket => self.tr(
                "PipeWire socket location unknown. Activity unknown.",
                "Emplacement du socket PipeWire inconnu. Activité inconnue.",
            ),
            ConnectionStatus::Offline => self.tr(
                "PipeWire unavailable. Activity unknown. Retrying…",
                "PipeWire indisponible. Activité inconnue. Nouvelle tentative…",
            ),
            ConnectionStatus::Discovering => self.tr(
                "Looking for playbacks. Activity unknown.",
                "Recherche de lectures en cours. Activité inconnue.",
            ),
            ConnectionStatus::Ready => self.tr("Live observation", "Observation en direct"),
        }
    }
    pub fn warnings(self, update: &Update) -> String {
        let mut warnings = Vec::new();
        if !update.editable {
            warnings.push(self.tr("Favorites cannot be edited. Fix preferences and restart.", "Modification des favoris désactivée. Corrigez les préférences et redémarrez le panneau.").into());
            warnings.push(diagnostics::describe(self, &update.startup_errors));
        }
        if update.history_failed {
            warnings.push(
                self.tr(
                    "Cannot read history. Saved profiles are hidden.",
                    "Historique illisible. Les profils mémorisés sont masqués.",
                )
                .into(),
            );
        }
        if let Some(error) = &update.save_error {
            warnings.push(
                self.tr(
                    "Favorite change was not saved.",
                    "La modification du favori n’a pas été enregistrée.",
                )
                .into(),
            );
            warnings.push(error.describe(self));
        }
        warnings.join("\n")
    }
    pub fn empty(self) -> &'static str {
        self.tr(
            "No applications in this view.",
            "Aucune application dans cette vue.",
        )
    }
    pub fn choices(self, suspended: bool) -> &'static str {
        if suspended {
            self.tr(
                "Saved choices · Global suspension requested",
                "Choix enregistrés · Suspension globale demandée",
            )
        } else {
            self.tr(
                "Saved choices · Rule status unknown",
                "Choix enregistrés · État des règles inconnu",
            )
        }
    }
}

impl Lang {
    pub fn display_error(self) -> &'static str {
        self.tr(
            "Cannot open the display.",
            "Impossible d’ouvrir l’affichage.",
        )
    }
}
#[cfg(test)]
mod tests {
    use super::Lang;
    use super::Lang::*;
    #[test]
    fn language_priority_plurals_and_levels() {
        assert_eq!(Lang::select(["de", "fr_CA.UTF-8", "en"]), Fr);
        assert_eq!(Lang::select(["en_GB", "fr"]), En);
        assert_eq!(Lang::select(["C"]), En);
        assert_eq!(Fr.count(0), "0 lecture");
        assert_eq!(En.count(1), "1 playback");
        assert_eq!(Fr.count(2), "2 lectures");
        assert_eq!(Fr.level(Some(0.125)), "0,125");
        assert_eq!(En.level(None), "unknown");
        assert_eq!(Fr.level(Some(0.)), "0");
        assert_ne!(En.level(Some(0.000001)), "0");
    }
}
