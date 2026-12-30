//! Compare only the two supplied readings. A missing map never inherits sides.
use super::{Lang, Levels, exact};
use volume_scout_panel_contract::{self as wire, Trend};

#[cfg_attr(test, derive(Clone))]
pub(super) struct Channels {
    pub(super) title: String,
    pub(super) summary: String,
    pub(super) note: String,
    pub(super) rows: Vec<(String, String, String)>,
    pub(super) levels: Vec<Option<[f64; 2]>>,
    pub(super) trends: Vec<Option<Trend>>,
    pub(super) order: Option<Order>,
    pub(super) by_side: bool,
}

impl From<Channels> for wire::Channels {
    fn from(ch: Channels) -> Self {
        Self {
            title: ch.title,
            rows: ch.rows,
            levels: ch.levels,
            trends: ch.trends,
            by_side: ch.by_side,
            order: ch.order.map(|o| wire::Order {
                same_sides: o.same_sides(),
                before: o.before,
                after: o.after,
            }),
        }
    }
}

#[cfg(test)]
impl Channels {
    // A returning map can leave equal numbers at the same index without
    // establishing a comparison. Only combine values with a known trend.
    pub(super) fn unchanged(&self, index: usize) -> bool {
        self.trends[index].is_some() && self.levels[index].is_some_and(|[a, b]| a == b)
    }
}

/// Each column lists (side, level) in the order received.
#[cfg_attr(test, derive(Clone))]
pub(super) struct Order {
    before: [(usize, f64); 2],
    after: [(usize, f64); 2],
}

fn received(pair: [f64; 2], reversed: bool) -> [(usize, f64); 2] {
    let mut entries = [(0, pair[0]), (1, pair[1])];
    if reversed {
        entries.reverse();
    }
    entries
}

impl Order {
    pub(super) fn same_sides(&self) -> bool {
        self.before[0] == self.after[1] && self.before[1] == self.after[0]
    }

    pub(super) fn same_ranks(&self) -> bool {
        !self.same_sides() && self.before.map(|e| e.1) == self.after.map(|e| e.1)
    }
}

pub(super) fn compare(lang: Lang, before: &Levels, after: &Levels) -> Channels {
    let stereo =
        |levels: &Levels| crate::model::stereo(levels.channels.as_deref(), levels.map.as_deref());
    let map_changed = before.map.is_some() && after.map.is_some() && before.map != after.map;
    let positions = lang.tr("Positions changed");
    let sides = [lang.tr("Left"), lang.tr("Right")];
    let mut rows = Vec::new();
    let mut trends = Vec::new();
    let mut levels = Vec::new();
    let mut order = None;
    let mut by_side = false;
    let trend = |a: f64, b: f64| {
        use std::cmp::Ordering::*;
        Some(match b.partial_cmp(&a)? {
            Greater => Trend::Up,
            Less => Trend::Down,
            Equal => Trend::Same,
        })
    };
    let (title, note) = match (stereo(before), stereo(after)) {
        (Some((old, a)), Some((new, b))) => {
            by_side = true;
            for (i, side) in sides.iter().enumerate() {
                rows.push((side.to_string(), exact(lang, old[i]), exact(lang, new[i])));
                levels.push(Some([old[i], new[i]]));
                trends.push(trend(old[i], new[i]));
            }
            if a != b {
                order = Some(Order {
                    before: received(old, a),
                    after: received(new, b),
                });
            }
            if a != b && old == new {
                (
                    lang.tr("Order reversed, same levels"),
                    lang.tr("Each side keeps its level in the new order."),
                )
            } else if a != b && before.channels == after.channels {
                (
                    lang.tr("Levels swap sides"),
                    lang.tr(
                        "The received levels stay in the same order. Only the positions reverse.",
                    ),
                )
            } else if a != b {
                (
                    lang.tr("Order and levels changed"),
                    lang.tr("Positions reverse. Compare each side separately."),
                )
            } else {
                (
                    if map_changed {
                        lang.tr("Position labels changed")
                    } else {
                        lang.tr("Levels by side")
                    },
                    lang.tr("Positions keep the same order."),
                )
            }
        }
        (None, Some((new, _)))
            if before.channels.is_none()
                || (before.map.is_none() && before.channels == after.channels) =>
        {
            for (i, side) in sides.iter().enumerate() {
                rows.push((side.to_string(), "—".into(), exact(lang, new[i])));
                levels.push(None);
                trends.push(None);
            }
            (
                if map_changed {
                    positions
                } else if before.map.is_none() && before.channels.is_some() {
                    lang.tr("Positions available")
                } else {
                    lang.tr("Levels available")
                },
                lang.tr("Only the latest reading identifies a level for each side."),
            )
        }
        _ => {
            let old = before.channels.as_deref().unwrap_or_default();
            let new = after.channels.as_deref().unwrap_or_default();
            for i in 0..old.len().max(new.len()) {
                let value = |v: &[f64]| v.get(i).map_or_else(|| "—".into(), |v| exact(lang, *v));
                rows.push((
                    lang.format(lang.tr("Index {index}"), &[("index", (i + 1).to_string())]),
                    value(old),
                    value(new),
                ));
                levels.push(old.get(i).zip(new.get(i)).map(|(&a, &b)| [a, b]));
                trends.push(match (old.get(i), new.get(i)) {
                    (Some(a), Some(b)) if before.map.is_some() || after.map.is_none() => {
                        trend(*a, *b)
                    }
                    _ => None,
                });
            }
            (
                if map_changed {
                    positions
                } else if after.channels.is_none() {
                    lang.tr("Levels unavailable")
                } else if after.map.is_none() && before.map.is_some() {
                    lang.tr("Positions unavailable")
                } else if before.map.is_none() && after.map.is_some() {
                    lang.tr("Positions available")
                } else {
                    lang.tr("Levels in received order")
                },
                if old.is_empty() && new.is_empty() {
                    lang.tr("Channel levels unavailable in both readings.")
                } else if before.map.is_none() && after.map.is_none() {
                    lang.tr("Positions unavailable. Compare by index only.")
                } else {
                    lang.tr("Numbers refer to the received order only.")
                },
            )
        }
    };
    // Localized search aliases cover every measured index, in received order.
    let summary = rows
        .iter()
        .enumerate()
        .map(|(i, (name, a, b))| {
            if after.channels.as_ref().is_none_or(|v| i >= v.len()) {
                lang.format(
                    lang.tr("{name} {value} (before)"),
                    &[("name", name.clone()), ("value", a.clone())],
                )
            } else if levels[i].is_none_or(|[old, new]| old == new) {
                super::reading(lang, name, b)
            } else {
                super::delta(lang, name, a, b)
            }
        })
        .collect::<Vec<_>>()
        .join(" · ");
    Channels {
        title: title.into(),
        summary,
        note: note.into(),
        rows,
        levels,
        trends,
        order,
        by_side,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{EN, FR};

    fn levels(values: &[f64], map: &[&str]) -> Levels {
        Levels {
            channels: Some(values.to_vec()),
            map: (!map.is_empty()).then(|| map.iter().map(|s| s.to_string()).collect()),
            ..Levels::default()
        }
    }

    #[test]
    fn diagram_follows_received_order_only_for_reversed_stereo() {
        let a = levels(&[0., 0.5], &["FL", "FR"]);
        let b = levels(&[0.5, 0.], &["4", "3"]);
        let c = levels(&[0.5, 0.], &["3", "4"]);
        let preserved = compare(FR, &a, &b);
        assert!(preserved.by_side);
        assert!(compare(EN, &a, &c).by_side);
        assert_eq!(preserved.trends, [Some(Trend::Same); 2]);
        assert_eq!(preserved.levels, [Some([0., 0.]), Some([0.5, 0.5])]);
        let diagram = preserved.order.unwrap();
        assert!(diagram.same_sides() && !diagram.same_ranks());
        assert_eq!(diagram.before, [(0, 0.), (1, 0.5)]);
        assert_eq!(diagram.after, [(1, 0.5), (0, 0.)]);
        let swapped = compare(EN, &b, &c);
        assert_eq!(swapped.trends, [Some(Trend::Up), Some(Trend::Down)]);
        assert_eq!(swapped.levels, [Some([0., 0.5]), Some([0.5, 0.])]);
        let diagram = swapped.order.unwrap();
        assert!(!diagram.same_sides() && diagram.same_ranks());
        assert_eq!(diagram.before, [(1, 0.5), (0, 0.)]);
        assert_eq!(diagram.after, [(0, 0.5), (1, 0.)]);
        let mixed = compare(EN, &a, &levels(&[1., 0.], &["FR", "FL"]))
            .order
            .unwrap();
        assert!(!mixed.same_sides() && !mixed.same_ranks());
        let ambiguous = levels(&[0., 1.], &["FR", "4"]);
        for other in [&c, &ambiguous, &Levels::default()] {
            assert!(compare(EN, &a, other).order.is_none());
        }
    }

    #[test]
    fn trends_require_comparable_levels_and_no_position_resumption() {
        let a = levels(&[2., 0., 0.5], &[]);
        let b = levels(&[10., 0., 0., 1.], &[]);
        let ranks = compare(FR, &a, &b);
        assert_eq!(
            [0, 1, 2, 3].map(|i| ranks.unchanged(i)),
            [false, true, false, false]
        );
        assert_eq!(
            ranks.trends,
            [Some(Trend::Up), Some(Trend::Same), Some(Trend::Down), None]
        );
        let missing = levels(&[0., 1.], &[]);
        let known = levels(&[1., 0.], &["FL", "FR"]);
        let stable = compare(EN, &known, &levels(&[1., 0.5], &["FL", "FR"]));
        assert!(stable.unchanged(0) && !stable.unchanged(1));
        let partial = compare(EN, &missing, &levels(&[0., 0.], &["FL", "FR"]));
        assert_eq!(partial.levels[0], Some([0., 0.]));
        assert!(!partial.unchanged(0));
        for other in [&missing, &Levels::default()] {
            let resumed = compare(EN, other, &known);
            assert!(!resumed.by_side);
            assert_eq!(resumed.trends, [None; 2]);
            assert_eq!(resumed.trends.len(), resumed.rows.len());
            assert!(resumed.order.is_none());
        }
    }

    #[test]
    fn reversed_order_preserves_or_reassigns_levels() {
        let a = levels(&[0., 0.5], &["FL", "FR"]);
        let b = levels(&[0.5, 0.], &["4", "3"]);
        let c = levels(&[0.5, 0.], &["3", "4"]);
        let preserved = compare(FR, &a, &b);
        assert_eq!(preserved.title, "Ordre inversé, mêmes niveaux");
        assert_eq!(preserved.summary, "Gauche 0× · Droite 0,5×");
        let swapped = compare(EN, &b, &c);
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
        assert_eq!(compare(FR, &a, &b).summary, "Rang 1 0,5× → 0× · Rang 2 0×");
        assert_eq!(compare(FR, &b, &c).summary, "Rang 1 0× · Rang 2 0× → 1×");
        let resumed = compare(FR, &c, &d);
        assert_eq!(resumed.summary, "Gauche 0× · Droite 1×");
        assert!(resumed.rows.iter().all(|row| row.1 == "—"));
        assert_eq!(
            compare(FR, &d, &e).summary,
            "Gauche 0× → 1× · Droite 1× → 0×"
        );
    }

    #[test]
    fn multi_channel_summary_includes_late_changes() {
        let a = levels(&[0., 1., 0., 1.], &[]);
        let b = levels(&[0., 1., 0., 0.5], &[]);
        let display = compare(EN, &a, &b);
        for index in 1..=4 {
            assert!(display.summary.contains(&format!("Index {index} ")));
        }
        assert!(display.summary.contains("Index 4 1× → 0.5×"));
        assert!(!display.by_side);
        assert_eq!(display.rows.len(), 4);
    }

    #[test]
    fn ambiguous_maps_and_missing_vectors_do_not_imply_side_changes() {
        let good = levels(&[0., 1.], &["FL", "FR"]);
        for map in [vec!["FL"], vec!["FL", "3"], vec!["0", "4"], vec!["FR", "?"]] {
            let other = levels(&[1., 0.], &map);
            for (a, b) in [(&good, &other), (&other, &good)] {
                assert!(
                    compare(EN, a, b)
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
        let resumed = compare(EN, &absent, &good);
        assert_eq!(resumed.summary, "Left 0× · Right 1×");
        assert!(
            compare(EN, &good, &absent)
                .rows
                .iter()
                .all(|row| row.2 == "—")
        );
    }
}
