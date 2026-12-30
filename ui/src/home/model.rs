//! Presentation rules over projected evidence. Ordering, equality classes
//! and the keys that can establish a difference belong to the backend.
use crate::{
    i18n::Lang,
    wire::{FIELDS, Group, Measurement, OpeningId},
};
use std::collections::BTreeMap;

pub(super) fn matches(group: &Group, query: &str) -> bool {
    if let Some(number) = query.strip_prefix('#')
        && !number.is_empty()
        && number.bytes().all(|c| c.is_ascii_digit())
    {
        return group.opening_terms.iter().any(|term| term == query);
    }
    group.search.contains(query)
}

pub(super) fn digest(tr: Lang, group: &Group) -> String {
    let mut notes: Vec<_> = group
        .highlights
        .iter()
        .take(2)
        .map(|row| format!("#{}\u{a0}{}", row.id, row.facts.join(", ")))
        .collect();
    if group.highlights.len() > 2 {
        notes.push(tr.tr("and others").to_owned());
    }
    [notes.join("  ·  ").as_str(), &group.differences]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("   ·   ")
}

pub(super) fn changes(row: &Measurement, pin: Option<&Measurement>) -> [bool; FIELDS] {
    std::array::from_fn(|i| {
        pin.is_some_and(|other| {
            row.facts[i]
                .iter()
                .any(|(key, value)| other.facts[i].get(key).is_some_and(|v| v != value))
        })
    })
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Layout {
    pub groups: Vec<Vec<OpeningId>>,
    pub changed: usize,
    pub incomplete: usize,
    pub same: usize,
}

impl Layout {
    pub fn summary(&self, tr: Lang, pin: Option<OpeningId>, isolate: bool) -> String {
        let Some(pin) = pin else {
            return tr
                .tr("Pin a reference to highlight differences.")
                .to_owned();
        };
        let same = if isolate {
            tr.plural("{n} hidden", "{n} hidden", self.same)
        } else {
            tr.plural("{n} identical", "{n} identical", self.same)
        };
        let changed = tr.plural("{n} with differences", "{n} with differences", self.changed);
        let incomplete = tr.plural("{n} to check", "{n} to check", self.incomplete);
        tr.fmt(
            "#{pin}  ·  {changed}  ·  {incomplete}  ·  {matches}",
            &[
                ("pin", &pin),
                ("changed", &changed),
                ("incomplete", &incomplete),
                ("matches", &same),
            ],
        )
    }
}

pub(super) fn layout(
    group: &Group,
    pin: Option<OpeningId>,
    sort: usize,
    reverse: bool,
    grouped: bool,
    isolate: bool,
) -> Layout {
    let rows: BTreeMap<_, _> = group.measurements.iter().map(|m| (m.id, m)).collect();
    let mut classes = BTreeMap::new();
    for ids in &group.identical {
        for &id in ids {
            classes.insert(id, ids[0]);
        }
    }
    let class = |id| classes.get(&id).copied().unwrap_or(id);
    let mut result = Layout::default();
    let reference = pin.and_then(|id| rows.get(&id).copied());
    if let Some(row) = reference {
        result.groups.push(vec![row.id]);
    }
    let mut leaders = BTreeMap::new();
    let mut append = |id| {
        let Some(&row) = rows.get(&id) else { return };
        if let Some(reference) = reference {
            if id == reference.id {
                return;
            }
            if class(id) == class(reference.id) {
                result.same += 1;
                if isolate {
                    return;
                }
            } else if changes(row, Some(reference)).contains(&true) {
                result.changed += 1;
            } else {
                result.incomplete += 1;
            }
        }
        let key = if grouped { class(id) } else { id };
        let index = *leaders.entry(key).or_insert_with(|| {
            result.groups.push(Vec::new());
            result.groups.len() - 1
        });
        result.groups[index].push(id);
    };
    if let Some(orders) = group.orders.get(sort) {
        for &id in &orders[usize::from(reverse)] {
            append(id);
        }
    } else {
        for &id in rows.keys() {
            append(id);
        }
    }
    result
}

/// Fit short readings first. The final three columns can use all the
/// remaining space for channel lists, positions and direct destinations.
pub(super) fn allocate(
    mut widths: [i32; FIELDS],
    wanted: [i32; FIELDS],
    available: i32,
) -> [i32; FIELDS] {
    let mut extra = (available - widths.iter().sum::<i32>()).max(0);
    let mut order: [usize; FIELDS] = std::array::from_fn(|i| i);
    order.sort_by_key(|&i| wanted[i] - widths[i]);
    for (n, i) in order.into_iter().enumerate() {
        let add = (wanted[i] - widths[i]).clamp(0, extra / (FIELDS - n) as i32);
        widths[i] += add;
        extra -= add;
    }
    for (i, width) in widths.iter_mut().enumerate().skip(FIELDS - 3) {
        let add = extra / (FIELDS - i) as i32;
        *width += add;
        extra -= add;
    }
    widths
}
