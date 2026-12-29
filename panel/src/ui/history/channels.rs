//! Compare only the two supplied readings. A missing map never inherits sides.
use super::{Lang, Levels, exact};
use gtk4::{self as gtk, Orientation::Vertical, prelude::*};

pub(super) struct Channels {
    pub(super) title: String,
    pub(super) summary: String,
    pub(super) note: String,
    pub(super) rows: Vec<(String, String, String)>,
    pub(super) levels: Vec<Option<[f64; 2]>>,
    pub(super) trends: Vec<Option<&'static str>>,
    pub(super) order: Option<Order>,
    pub(super) by_side: bool,
}

impl Channels {
    // A returning map can leave equal numbers at the same index without
    // establishing a comparison. Only combine values with a known trend.
    pub(super) fn unchanged(&self, index: usize) -> bool {
        self.trends[index].is_some() && self.levels[index].is_some_and(|[a, b]| a == b)
    }
}

/// Each column lists (side, level) in the order received.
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

    // Connect equal indices only when the vector itself is unchanged.
    // Otherwise follow each side across the reversal, including mixed edits.
    pub(super) fn diagram(&self, lang: Lang) -> gtk::Box {
        let by_rank = self.same_ranks();
        let root = gtk::Box::new(Vertical, 0);
        root.add_css_class("vs-h-rule");
        let grid = gtk::Grid::builder()
            .column_homogeneous(true)
            .column_spacing(6)
            .build();
        for (column, entries) in [(0, self.before), (7, self.after)] {
            let ends = gtk::Box::new(Vertical, 0);
            ends.set_homogeneous(true);
            for (side, level) in entries {
                let name = [lang.tr("Left", "Gauche"), lang.tr("Right", "Droite")][side];
                let value = exact(lang, level);
                let label = gtk::Label::builder()
                    .selectable(true)
                    .label(if column == 0 {
                        format!("{name}  {value}")
                    } else {
                        format!("{value}  {name}")
                    })
                    .xalign(if column == 0 { 1. } else { 0. })
                    .wrap(true)
                    .wrap_mode(gtk::pango::WrapMode::WordChar)
                    .build();
                label.set_margin_top(if by_rank { 9 } else { 15 });
                label.set_margin_bottom(label.margin_top());
                ends.append(&label);
            }
            grid.attach(&ends, column, 0, 3, 1);
        }
        let lines = gtk::DrawingArea::new();
        lines.set_accessible_role(gtk::AccessibleRole::Presentation);
        let first_side = self.before[0].0;
        lines.set_draw_func(move |area, cr, width, height| {
            let (w, h) = (f64::from(width), f64::from(height));
            for n in [0, 1] {
                let y = h * (0.25 + f64::from(n) * 0.5);
                let end = if by_rank { y } else { h - y };
                let dashed = if by_rank {
                    n == 1
                } else {
                    n != first_side as i32
                };
                cr.set_source_color(&area.color());
                cr.set_line_width(if by_rank { 2. } else { 3. });
                if dashed {
                    cr.set_dash(&[7., 5.], 0.);
                }
                cr.move_to(4., y);
                cr.curve_to(w * 0.44, y, w * 0.56, end, w - 4., end);
                let _ = cr.stroke();
                cr.set_dash(&[], 0.);
                cr.set_source_color(&area.color());
                for (x, y) in [(4., y), (w - 4., end)] {
                    cr.arc(x, y, 3., 0., std::f64::consts::TAU);
                    let _ = cr.fill();
                }
            }
        });
        grid.attach(&lines, 3, 0, 4, 1);
        root.append(&grid);
        root
    }
}

pub(super) fn compare(lang: Lang, before: &Levels, after: &Levels) -> Channels {
    let stereo =
        |levels: &Levels| crate::model::stereo(levels.channels.as_deref(), levels.map.as_deref());
    let tr = |en, fr| lang.tr(en, fr);
    let map_changed = before.map.is_some() && after.map.is_some() && before.map != after.map;
    let positions = tr("Positions changed", "Positions modifiées");
    let sides = [tr("Left", "Gauche"), tr("Right", "Droite")];
    let mut rows = Vec::new();
    let mut trends = Vec::new();
    let mut levels = Vec::new();
    let mut order = None;
    let mut by_side = false;
    let trend = |a: f64, b: f64| {
        use std::cmp::Ordering::*;
        Some(match b.partial_cmp(&a)? {
            Greater => tr("↗ Up", "↗ Hausse"),
            Less => tr("↘ Down", "↘ Baisse"),
            Equal => tr("Same", "Identique"),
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
                levels.push(None);
                trends.push(None);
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
        levels,
        trends,
        order,
        by_side,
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
    fn diagram_follows_received_order_only_for_reversed_stereo() {
        let a = levels(&[0., 0.5], &["FL", "FR"]);
        let b = levels(&[0.5, 0.], &["4", "3"]);
        let c = levels(&[0.5, 0.], &["3", "4"]);
        let preserved = compare(Lang::Fr, &a, &b);
        assert!(preserved.by_side);
        assert!(compare(Lang::En, &a, &c).by_side);
        assert_eq!(preserved.trends, [Some("Identique"); 2]);
        assert_eq!(preserved.levels, [Some([0., 0.]), Some([0.5, 0.5])]);
        let diagram = preserved.order.unwrap();
        assert!(diagram.same_sides() && !diagram.same_ranks());
        assert_eq!(diagram.before, [(0, 0.), (1, 0.5)]);
        assert_eq!(diagram.after, [(1, 0.5), (0, 0.)]);
        let swapped = compare(Lang::En, &b, &c);
        assert_eq!(swapped.trends, [Some("↗ Up"), Some("↘ Down")]);
        assert_eq!(swapped.levels, [Some([0., 0.5]), Some([0.5, 0.])]);
        let diagram = swapped.order.unwrap();
        assert!(!diagram.same_sides() && diagram.same_ranks());
        assert_eq!(diagram.before, [(1, 0.5), (0, 0.)]);
        assert_eq!(diagram.after, [(0, 0.5), (1, 0.)]);
        let mixed = compare(Lang::En, &a, &levels(&[1., 0.], &["FR", "FL"]))
            .order
            .unwrap();
        assert!(!mixed.same_sides() && !mixed.same_ranks());
        let ambiguous = levels(&[0., 1.], &["FR", "4"]);
        for other in [&c, &ambiguous, &Levels::default()] {
            assert!(compare(Lang::En, &a, other).order.is_none());
        }
    }

    #[test]
    fn trends_require_comparable_levels_and_no_position_resumption() {
        let a = levels(&[2., 0., 0.5], &[]);
        let b = levels(&[10., 0., 0., 1.], &[]);
        let ranks = compare(Lang::Fr, &a, &b);
        assert_eq!(
            [0, 1, 2, 3].map(|i| ranks.unchanged(i)),
            [false, true, false, false]
        );
        assert_eq!(
            ranks.trends,
            [Some("↗ Hausse"), Some("Identique"), Some("↘ Baisse"), None]
        );
        let missing = levels(&[0., 1.], &[]);
        let known = levels(&[1., 0.], &["FL", "FR"]);
        let stable = compare(Lang::En, &known, &levels(&[1., 0.5], &["FL", "FR"]));
        assert!(stable.unchanged(0) && !stable.unchanged(1));
        let partial = compare(Lang::En, &missing, &levels(&[0., 0.], &["FL", "FR"]));
        assert_eq!(partial.levels[0], Some([0., 0.]));
        assert!(!partial.unchanged(0));
        for other in [&missing, &Levels::default()] {
            let resumed = compare(Lang::En, other, &known);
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
