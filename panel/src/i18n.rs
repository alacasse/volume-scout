//! Panel messages and localized measurements.
mod catalog;
#[cfg(test)]
pub(crate) use catalog::{EN, FR};
pub(crate) use catalog::{Lang, Language, inventory};
pub mod diagnostics;
mod readings;

use crate::backend::{ConnectionStatus, StartError, Update};
use std::collections::BTreeMap;
use volume_scout_observer::{Connections, Coverage, GraphId, Port};

impl Lang {
    pub fn count(self, n: usize) -> String {
        self.format(
            self.plural("{count} playback", "{count} playbacks", n),
            &[("count", n.to_string())],
        )
    }

    pub fn level(self, value: Option<f64>) -> String {
        let Some(value) = value else {
            return self.tr("unknown").into();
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
        self.decimal(&s)
    }
}

/// Local to one observation or comparison, in received order, before first.
/// Shared by the journal evidence and the original searchable descriptions.
#[derive(Default)]
pub(crate) struct PortLabels(BTreeMap<GraphId, usize>);

#[derive(Clone, serde::Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PortLabel {
    pub number: usize,
    pub channel: Option<String>,
    pub label: String,
}

impl PortLabels {
    pub fn get(&mut self, lang: Lang, p: &Port) -> PortLabel {
        let next = self.0.len() + 1;
        let number = *self.0.entry(p.id).or_insert(next);
        let channel = p
            .channel
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.replace(char::is_control, " "));
        let label = match &channel {
            Some(name) => format!("{name} [{number}]"),
            None => lang.format(lang.tr("Port {number}"), &[("number", number.to_string())]),
        };
        PortLabel {
            number,
            channel,
            label,
        }
    }
}

impl Lang {
    pub fn history_links(self, before: &Connections, after: &Connections) -> (String, String) {
        let count = |view: &Connections| {
            view.destinations
                .iter()
                .map(|d| d.links.len())
                .sum::<usize>()
        };
        let (old, new) = (count(before), count(after));
        let value = if old == new {
            self.tr("Ports changed").to_owned()
        } else {
            format!("{old} → {new}")
        };
        let caption = format!("{}\n{value}", self.tr("Links"));
        let views = [(self.tr("Before"), before), (self.tr("After"), after)];
        (caption, self.describe_links(views))
    }

    pub fn history_resumed(self, view: &Connections) -> String {
        self.describe_links([(self.tr("Observed"), view)])
    }

    fn describe_links<const N: usize>(self, views: [(&str, &Connections); N]) -> String {
        let mut lines = Vec::new();
        for (when, view) in views {
            lines.push(format!("{when} · {}", self.connections(Some(view))));
        }
        let mut ports = PortLabels::default();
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
                        ports.get(self, &link.output).label,
                        ports.get(self, &link.input).label,
                        self.link_state(link.state)
                    ));
                }
            }
        }
        lines.join("\n")
    }

    pub fn unattributed(self) -> &'static str {
        self.ctx("inventory", "Unattributed playbacks")
    }
    pub fn startup(self, error: StartError) -> &'static str {
        match error {
            StartError::Paths => self.tr(
                "Cannot locate preferences or state files. Check HOME and the XDG directories.",
            ),
            StartError::Spawn => self.tr("Cannot start observation."),
        }
    }
    pub fn status(self, status: ConnectionStatus) -> &'static str {
        match status {
            ConnectionStatus::MissingSocket => {
                self.tr("PipeWire socket location unknown. Activity unknown.")
            }
            ConnectionStatus::Offline => {
                self.tr("PipeWire unavailable. Activity unknown. Retrying…")
            }
            ConnectionStatus::Discovering => self.tr("Looking for playbacks. Activity unknown."),
            ConnectionStatus::Ready => self.tr("Live observation"),
        }
    }
    pub fn warnings(self, update: &Update) -> String {
        let mut warnings = Vec::new();
        if !update.editable {
            warnings.push(
                self.tr("Favorites cannot be edited. Fix preferences and restart.")
                    .into(),
            );
            warnings.push(diagnostics::describe(self, &update.startup_errors));
        }
        if update.history_failed {
            warnings.push(
                self.tr("Cannot read history. Saved profiles are hidden.")
                    .into(),
            );
        }
        if let Some(error) = &update.save_error {
            warnings.push(self.tr("Favorite change was not saved.").into());
            warnings.push(error.describe(self));
        }
        warnings.join("\n")
    }
    pub fn empty(self) -> &'static str {
        self.tr("No applications in this view.")
    }
}

#[cfg(test)]
mod tests {
    use super::Lang;
    use super::{EN as En, FR as Fr};
    #[test]
    fn favorite_diagnostics_show_positions_keys_and_hints() {
        use crate::{demo::Demo, favorites::SaveError};
        use std::sync::Arc;
        use volume_scout_config::Config;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "version = 1\ntypo = 1\n[applications.radio]\nfavorite = 1\nunknown = 1\nidentities = [{name = 'Radio'}]\n",
        )
        .unwrap();
        let mut update = Demo::new(En).take().unwrap();
        update.editable = false;
        update.startup_errors = Arc::new(Config::load(&path).unwrap_err());
        let save = SaveError::File(Config::load(&path).unwrap_err());
        for (lang, correction) in [(Fr, "sans guillemets"), (En, "without quotes")] {
            for text in [lang.warnings(&update), save.describe(lang)] {
                assert!(text.contains("config.toml:2:1 · typo"), "{text}");
                assert!(
                    text.contains("config.toml:4:12 · applications.radio.favorite"),
                    "{text}"
                );
                assert!(
                    text.contains("config.toml:5:1 · applications.radio.unknown"),
                    "{text}"
                );
                assert!(text.contains(correction), "{text}");
                assert!(text.contains("version, applications"), "{text}");
                assert!(text.contains("name, favorite, identities"), "{text}");
            }
        }
    }

    #[test]
    fn invalid_application_options_retain_the_line_and_corrective_hint() {
        use volume_scout_config::Config;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (body, line, key, en, fr) in [
            (
                "name = 2\nidentities = [{name = 'Radio'}]",
                3,
                "applications.radio.name",
                "quoted string",
                "entre guillemets",
            ),
            (
                "identities = [{name = 'Radio', typo = 1}]",
                3,
                "applications.radio.identities[0].typo",
                "Unknown key",
                "Clé inconnue",
            ),
            (
                "favorite = true\nfavorite = false",
                4,
                "favorite",
                "duplicate key",
                "clé en double",
            ),
        ] {
            std::fs::write(
                &path,
                format!("version = 1\n[applications.radio]\n{body}\n"),
            )
            .unwrap();
            let errors = Config::load(&path).unwrap_err();
            for (lang, correction) in [(En, en), (Fr, fr)] {
                let text = super::diagnostics::describe(lang, &errors);
                assert!(text.contains(&format!("config.toml:{line}:")), "{text}");
                assert!(text.contains(&format!(" · {key} — ")), "{text}");
                assert!(text.contains(correction), "{text}");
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
            assert!(text.contains("2 destinations") && text.contains(lang.tr("Unnamed")));
            assert_eq!(text.matches('→').count(), 4);
            view.destinations.clear();
            view.coverage = Coverage::Lost;
            assert!(
                lang.history_resumed(&view)
                    .contains(lang.tr("Links unknown"))
            );
        }
    }
    #[test]
    fn language_priority_plurals_and_levels() {
        // Keep this fallback fixture valid when a regional catalog is added.
        let languages: Vec<_> = super::inventory()
            .filter(|l| matches!(l.id, "en" | "fr"))
            .collect();
        assert_eq!(Lang::system(["de", "fr_CA.UTF-8", "en"], &languages), Fr);
        assert_eq!(Lang::system(["en_GB", "fr"], &languages), En);
        assert_eq!(Lang::system(["C"], &languages), En);
        assert_eq!(Fr.count(0), "0 lecture");
        assert_eq!(En.count(1), "1 playback");
        assert_eq!(Fr.count(2), "2 lectures");
        assert_eq!(Fr.level(Some(0.125)), "0,125");
        assert_eq!(En.level(None), "unknown");
        assert_eq!(Fr.level(Some(0.)), "0");
        assert_ne!(En.level(Some(0.000001)), "0");
    }
}
