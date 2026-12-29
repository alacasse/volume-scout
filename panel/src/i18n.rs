//! English source and French translation, selected from GLib's ordered locales.
pub mod diagnostics;
mod readings;

use crate::backend::{ConnectionStatus, StartError, Update};
use std::collections::BTreeMap;
use volume_scout_observer::{Connections, Coverage, Port};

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
            // For one complete recovery the summary already names the sole
            // destination and includes the aggregate state of its links.
            let single = N == 1 && view.coverage == Coverage::Ready && view.destinations.len() == 1;
            for destination in &view.destinations {
                if !single {
                    lines.push(format!("{when} · {}", self.destination(destination)));
                }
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
        self.tr(
            "Refresh saved settings",
            "Actualiser les réglages mémorisés",
        )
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
            warnings.push(diagnostics::panel_message(self, &update.startup_errors));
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
    fn favorite_diagnostics_keep_positions_and_corrections_without_offering_legacy_options() {
        use crate::{demo::Demo, favorites::SaveError};
        use std::sync::Arc;
        use volume_scout_config::{Config, LoadError};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "version = 1\ntypo = 1\n[protection]\nsuspended = 1\nunknown = 1\n",
        )
        .unwrap();
        let errors = || {
            let LoadError::BlockManagedCorrections(errors) = Config::load(&path).unwrap_err();
            errors
        };
        let mut update = Demo::new(En).take().unwrap();
        update.editable = false;
        update.startup_errors = Arc::new(errors());
        let save = SaveError::File(errors());
        for (lang, correction) in [(Fr, "sans guillemets"), (En, "without quotes")] {
            for text in [lang.warnings(&update), save.describe(lang)] {
                assert!(text.contains("config.toml:2:1 · typo"), "{text}");
                assert!(text.contains("config.toml:4:13"), "{text}");
                assert!(text.contains("config.toml:5:1"), "{text}");
                assert!(text.contains(correction), "{text}");
                assert!(text.contains("version, applications"), "{text}");
                assert!(
                    !text.contains("protect") && !text.contains("suspended"),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn invalid_application_options_retain_the_line_and_corrective_hint() {
        use volume_scout_config::{Config, LoadError};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (body, line, en, fr) in [
            (
                "gain = 2\nidentities = [{name = 'Radio'}]",
                3,
                "0 to 1",
                "0 et 1",
            ),
            (
                "identities = [{name = 'Radio', excluded = 1}]",
                3,
                "without quotes",
                "sans guillemets",
            ),
            (
                "protected = true\nprotected = false",
                4,
                "duplicate key",
                "clé en double",
            ),
        ] {
            std::fs::write(
                &path,
                format!("version = 1\n[applications.radio]\n{body}\n"),
            )
            .unwrap();
            let LoadError::BlockManagedCorrections(errors) = Config::load(&path).unwrap_err();
            for (lang, correction) in [(En, en), (Fr, fr)] {
                let text = super::diagnostics::panel_message(lang, &errors);
                assert!(text.contains(&format!("config.toml:{line}:")), "{text}");
                assert!(text.contains(correction), "{text}");
                for key in ["gain", "excluded", "protected"] {
                    assert!(!text.contains(key), "{text}");
                }
            }
        }
    }

    #[test]
    fn resumed_link_details_name_a_single_destination_once_and_keep_each_port() {
        use crate::demo::Demo;
        use volume_scout_observer::{Coverage, LinkState, NodeKind};
        let frame = Demo::new(En).take().unwrap();
        let initial = frame.snapshot.connections.values().find(|view| {
            matches!(view.destinations.as_slice(), [d] if d.node.kind == NodeKind::Sink && d.links.len() == 2)
        }).unwrap();
        for (lang, name, heading, active, unknown) in [
            (
                En,
                "Headphones",
                "Observed · Logical output · Headphones",
                "Active",
                "State unknown",
            ),
            (
                Fr,
                "Casque",
                "Observé · Sortie logique · Casque",
                "Active",
                "État inconnu",
            ),
        ] {
            let mut view = initial.clone();
            view.destinations[0].node.name = Some(name.into());
            let text = lang.history_resumed(&view);
            assert_eq!(text.matches(heading).count(), 1);
            assert_eq!(text.matches(active).count(), 2);
            assert!(text.contains("FL [1] → FL [2]") && text.contains("FR [3] → FR [4]"));
            view.destinations[0].links[0].state = LinkState::Unknown;
            let text = lang.history_resumed(&view);
            assert!(text.contains(unknown) && text.contains(active));
            assert_eq!(text.matches(name).count(), 1);
            let mut other = view.destinations[0].clone();
            other.node.id.generation += 1;
            other.node.name = None;
            view.destinations.push(other);
            let text = lang.history_resumed(&view);
            assert!(
                text.contains("2 destinations") && text.contains(lang.tr("Unnamed", "Sans nom"))
            );
            assert_eq!(text.matches('→').count(), 4);
            view.destinations.clear();
            view.coverage = Coverage::Lost;
            assert!(
                lang.history_resumed(&view)
                    .contains(lang.tr("Links unknown", "Liaisons inconnues"))
            );
        }
    }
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
