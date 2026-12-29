//! Compare only the two supplied readings. A missing map never inherits sides.
use super::{Lang, Levels, exact};

pub(super) struct Channels {
    pub(super) title: String,
    pub(super) summary: String,
    pub(super) note: String,
    pub(super) rows: Vec<(String, String, String)>,
}

pub(super) fn compare(lang: Lang, before: &Levels, after: &Levels) -> Channels {
    let stereo =
        |levels: &Levels| crate::model::stereo(levels.channels.as_deref(), levels.map.as_deref());
    let tr = |en, fr| lang.tr(en, fr);
    let map_changed = before.map.is_some() && after.map.is_some() && before.map != after.map;
    let positions = tr("Positions changed", "Positions modifiées");
    let sides = [tr("Left", "Gauche"), tr("Right", "Droite")];
    let mut rows = Vec::new();
    let (title, note) = match (stereo(before), stereo(after)) {
        (Some((old, a)), Some((new, b))) => {
            for (i, side) in sides.iter().enumerate() {
                rows.push((side.to_string(), exact(lang, old[i]), exact(lang, new[i])));
            }
            if a != b && old == new {
                (
                    tr(
                        "Order reversed, same levels",
                        "Ordre inversé, mêmes niveaux",
                    ),
                    tr(
                        "Each side keeps its level in the new order.",
                        "Chaque côté garde son niveau dans le nouvel ordre.",
                    ),
                )
            } else if a != b && before.channels == after.channels {
                (
                    tr("Levels swap sides", "Les niveaux changent de côté"),
                    tr(
                        "The received levels stay in the same order. Only the positions reverse.",
                        "Les niveaux arrivent dans le même ordre. Seules les positions s’inversent.",
                    ),
                )
            } else if a != b {
                (
                    tr("Order and levels changed", "Ordre et niveaux modifiés"),
                    tr(
                        "Positions reverse. Compare each side separately.",
                        "Les positions s’inversent. Chaque ligne compare le même côté.",
                    ),
                )
            } else {
                (
                    if map_changed {
                        tr("Position labels changed", "Libellés de position modifiés")
                    } else {
                        tr("Levels by side", "Niveaux par côté")
                    },
                    tr(
                        "Positions keep the same order.",
                        "Les positions gardent le même ordre.",
                    ),
                )
            }
        }
        (None, Some((new, _)))
            if before.channels.is_none()
                || (before.map.is_none() && before.channels == after.channels) =>
        {
            for (i, side) in sides.iter().enumerate() {
                rows.push((side.to_string(), "—".into(), exact(lang, new[i])));
            }
            (
                if map_changed {
                    positions
                } else if before.map.is_none() && before.channels.is_some() {
                    tr("Positions available", "Positions disponibles")
                } else {
                    tr("Levels available", "Niveaux disponibles")
                },
                tr(
                    "Only the latest reading identifies a level for each side.",
                    "Seul le dernier relevé associe un niveau à chaque côté.",
                ),
            )
        }
        _ => {
            let old = before.channels.as_deref().unwrap_or_default();
            let new = after.channels.as_deref().unwrap_or_default();
            for i in 0..old.len().max(new.len()) {
                let value = |v: &[f64]| v.get(i).map_or_else(|| "—".into(), |v| exact(lang, *v));
                rows.push((
                    format!("{} {}", tr("Index", "Rang"), i + 1),
                    value(old),
                    value(new),
                ));
            }
            (
                if map_changed {
                    positions
                } else if after.channels.is_none() {
                    tr("Levels unavailable", "Niveaux indisponibles")
                } else if after.map.is_none() && before.map.is_some() {
                    tr("Positions unavailable", "Positions indisponibles")
                } else if before.map.is_none() && after.map.is_some() {
                    tr("Positions available", "Positions disponibles")
                } else {
                    tr("Levels in received order", "Niveaux dans l’ordre reçu")
                },
                if old.is_empty() && new.is_empty() {
                    tr(
                        "Channel levels unavailable in both readings.",
                        "Niveaux indisponibles dans les deux relevés.",
                    )
                } else if before.map.is_none() && after.map.is_none() {
                    tr(
                        "Positions unavailable. Compare by index only.",
                        "Positions indisponibles. Seuls les rangs sont comparables.",
                    )
                } else {
                    tr(
                        "Numbers refer to the received order only.",
                        "Les numéros indiquent seulement le rang reçu.",
                    )
                },
            )
        }
    };
    // Give priority to changed indices in a long vector. Keep all indices
    // in received order in the inspector.
    let changes_only = rows.len() > 2 && rows.iter().any(|(_, a, b)| a != b);
    let mut summary = rows
        .iter()
        .filter(|(_, a, b)| !changes_only || a != b)
        .take(2)
        .map(|(name, a, b)| {
            if b == "—" {
                format!("{name} {a} ({})", tr("before", "avant"))
            } else if a == b || a == "—" {
                format!("{name} {b}")
            } else {
                format!("{name} {a} → {b}")
            }
        })
        .collect::<Vec<_>>()
        .join(" · ");
    if rows.len() > 2 {
        summary.push_str(" · …");
    }
    Channels {
        title: title.into(),
        summary,
        note: note.into(),
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(values: &[f64], map: &[&str]) -> Levels {
        Levels {
            channels: Some(values.to_vec()),
            map: (!map.is_empty()).then(|| map.iter().map(|s| s.to_string()).collect()),
            ..Levels::default()
        }
    }

    #[test]
    fn reversed_order_preserves_or_reassigns_levels() {
        let a = levels(&[0., 0.5], &["FL", "FR"]);
        let b = levels(&[0.5, 0.], &["4", "3"]);
        let c = levels(&[0.5, 0.], &["3", "4"]);
        let preserved = compare(Lang::Fr, &a, &b);
        assert_eq!(preserved.title, "Ordre inversé, mêmes niveaux");
        assert_eq!(preserved.summary, "Gauche 0× · Droite 0,5×");
        let swapped = compare(Lang::En, &b, &c);
        assert_eq!(swapped.title, "Levels swap sides");
        assert_eq!(swapped.summary, "Left 0× → 0.5× · Right 0.5× → 0×");
    }

    #[test]
    fn positions_resume_without_comparing_across_missing_maps() {
        let a = levels(&[0.5, 0.], &["FL", "FR"]);
        let b = levels(&[0., 0.], &[]);
        let c = levels(&[0., 1.], &[]);
        let d = levels(&[0., 1.], &["FL", "FR"]);
        let e = levels(&[1., 0.], &["FL", "FR"]);
        assert_eq!(
            compare(Lang::Fr, &a, &b).summary,
            "Rang 1 0,5× → 0× · Rang 2 0×"
        );
        assert_eq!(
            compare(Lang::Fr, &b, &c).summary,
            "Rang 1 0× · Rang 2 0× → 1×"
        );
        let resumed = compare(Lang::Fr, &c, &d);
        assert_eq!(resumed.summary, "Gauche 0× · Droite 1×");
        assert!(resumed.rows.iter().all(|row| row.1 == "—"));
        assert_eq!(
            compare(Lang::Fr, &d, &e).summary,
            "Gauche 0× → 1× · Droite 1× → 0×"
        );
    }

    #[test]
    fn multi_channel_summary_includes_late_changes() {
        let a = levels(&[0., 1., 0., 1.], &[]);
        let b = levels(&[0., 1., 0., 0.5], &[]);
        let display = compare(Lang::En, &a, &b);
        assert!(display.summary.contains("Index 4 1× → 0.5×"));
        assert_eq!(display.rows.len(), 4);
    }

    #[test]
    fn ambiguous_maps_and_missing_vectors_do_not_imply_side_changes() {
        let good = levels(&[0., 1.], &["FL", "FR"]);
        for map in [vec!["FL"], vec!["FL", "3"], vec!["0", "4"], vec!["FR", "?"]] {
            let other = levels(&[1., 0.], &map);
            for (a, b) in [(&good, &other), (&other, &good)] {
                assert!(
                    compare(Lang::En, a, b)
                        .rows
                        .iter()
                        .all(|row| row.0.starts_with("Index"))
                );
            }
        }
        let absent = Levels {
            channels: None,
            ..good.clone()
        };
        let resumed = compare(Lang::En, &absent, &good);
        assert_eq!(resumed.summary, "Left 0× · Right 1×");
        assert!(
            compare(Lang::En, &good, &absent)
                .rows
                .iter()
                .all(|row| row.2 == "—")
        );
    }
}
