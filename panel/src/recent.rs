//! Window-local observations in reception order. Never compare snapshots:
//! an opening can change several times and close between two GTK frames.
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, SystemTime},
};
use volume_scout_core::{
    Activity, Application, ApplicationId, Catalog, IdentityId, Playback, PlaybackId,
};
use volume_scout_native::Change;

const LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub received: u64,
    pub at: SystemTime,
    pub opening: PlaybackId,
    pub app: Option<ApplicationId>,
    pub label: Arc<str>,
    /// Independent (previous, current) pairs for changes in this reception.
    pub gain: Option<(f64, f64)>,
    pub ceiling: Option<(f64, f64)>,
    pub mute: Option<bool>,
}

struct Baseline {
    member: IdentityId,
    gain: Option<f64>,
    ceiling: Option<f64>,
}

fn difference(previous: Option<f64>, current: Option<f64>) -> Option<(f64, f64)> {
    previous.zip(current).filter(|(a, b)| a != b)
}

// Iterate newest first. A simultaneous change can outlive one of its two
// retention windows. Expire only that field, preserving the reception ID.
#[derive(Default)]
struct Retention {
    gains: usize,
    ceilings: usize,
}

impl Retention {
    fn keep(&mut self, entry: &mut Entry) -> bool {
        if entry.gain.is_some() {
            self.gains += 1;
            if self.gains > LIMIT {
                entry.gain = None;
            }
        }
        if entry.ceiling.is_some() {
            self.ceilings += 1;
            if self.ceilings > LIMIT {
                entry.ceiling = None;
            }
        }
        entry.gain.is_some() || entry.ceiling.is_some()
    }
}

#[derive(Default)]
pub(crate) struct Recent {
    previous: BTreeMap<PlaybackId, Baseline>,
    changes: VecDeque<Entry>,
}

impl Recent {
    pub fn entries(&self) -> Vec<Entry> {
        self.entries_with_seed(&[])
    }

    /// The optional demo seed predates every interactive reception.
    pub fn entries_with_seed(&self, seed: &[Entry]) -> Vec<Entry> {
        let mut entries: Vec<_> = self.changes.iter().chain(seed).cloned().collect();
        if !seed.is_empty() {
            let mut retention = Retention::default();
            entries.retain_mut(|entry| retention.keep(entry));
        }
        entries
    }

    pub fn disconnect(&mut self) {
        self.previous.clear();
    }

    pub fn withdraw(&mut self, id: PlaybackId) {
        self.previous.remove(&id);
        self.changes.retain(|entry| entry.opening != id);
    }

    pub fn observe(&mut self, change: &Change, catalog: &Catalog, received: u64) {
        let target = match change {
            Change::Ready => {
                self.disconnect();
                None // Seed from the first complete inventory, without inventing a change.
            }
            Change::Props(_, id) | Change::Identified(_, id) => Some(*id),
            Change::Removed(_, id) => {
                self.previous.remove(id);
                return;
            }
            Change::Gap | Change::Lost => return self.disconnect(),
            Change::Added(..) | Change::State(..) | Change::Profiles { .. } => return,
        };
        // Only product-attributed playbacks in a complete inventory qualify.
        // Neither raw stream evidence nor profile keys are display labels.
        for app in catalog.applications() {
            if let Activity::Active(open) = app.activity {
                for playback in open {
                    if target.is_none_or(|id| playback.id == id) {
                        self.sample(playback, app, change, received);
                        if target.is_some() {
                            return;
                        }
                    }
                }
            }
        }
        if let Some(id) = target {
            self.previous.remove(&id);
        }
    }

    fn sample(
        &mut self,
        playback: &Playback,
        app: Application<'_>,
        change: &Change,
        received: u64,
    ) {
        let id = playback.id;
        let Some(member) = playback.identity else {
            self.previous.remove(&id);
            return;
        };
        // Each Props replaces both baselines, even when one value is absent.
        // A state notification never reaches this path.
        let current = Baseline {
            member,
            gain: playback.gain,
            ceiling: playback.ceiling,
        };
        let Some(previous) = self.previous.insert(id, current) else {
            return;
        };
        if !matches!(change, Change::Props(..)) || previous.member != member {
            return;
        }
        let gain = difference(previous.gain, playback.gain);
        let ceiling = difference(previous.ceiling, playback.ceiling);
        if gain.is_none() && ceiling.is_none() {
            return;
        }
        self.changes.push_front(Entry {
            received,
            at: SystemTime::now(),
            opening: id,
            app: Some(app.id),
            label: app.label.into(),
            gain,
            ceiling,
            mute: playback.mute,
        });
        if self.changes.len() > LIMIT {
            let mut retention = Retention::default();
            self.changes.retain_mut(|entry| retention.keep(entry));
        }
    }
}

/// Called only by the standalone demo. No fixture enters the worker.
pub(crate) fn demo_entries() -> Vec<Entry> {
    let now = SystemTime::now();
    let mut gains = [0.5, 0.25, 1.0];
    let mut entries = Vec::new();
    for i in 0..LIMIT {
        let player = i % gains.len();
        let after = [0.125, 0.5, 0.0, 1.0, 0.25][i % 5];
        let before = std::mem::replace(&mut gains[player], after);
        entries.push(Entry {
            received: i as u64 + 1,
            at: now - Duration::from_secs((LIMIT - i) as u64 * 7),
            opening: PlaybackId(101 + player as u64),
            app: None,
            label: ["Chromium", "Chromium", "Firefox"][player].into(),
            gain: Some((before, after)),
            ceiling: None,
            mute: [Some(false), None, Some(true)][i % 3],
        });
    }
    entries.reverse();
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use volume_scout_observer::Serial;

    fn sample(id: u64, gain: Option<f64>) -> Playback {
        Playback {
            id: PlaybackId(id),
            identity: Some(IdentityId(1)),
            gain,
            ceiling: None,
            mute: None,
            channels: None,
            scope: None,
        }
    }

    fn catalog() -> Catalog {
        Catalog::new([
            (IdentityId(1), "Radio".into()),
            (IdentityId(2), "Other".into()),
        ])
        .unwrap()
    }

    #[test]
    fn captures_interleaved_openings_before_one_frame_even_if_closed() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let mut open = vec![sample(1, Some(0.5)), sample(2, Some(1.))];
        catalog.replace_playbacks(Some(open.clone())).unwrap();
        recent.observe(&Change::Ready, &catalog, 1);
        for (n, (index, gain)) in [(1, 0.25), (0, 0.), (1, 1.), (1, 1.)]
            .into_iter()
            .enumerate()
        {
            let playback = &mut open[index];
            playback.gain = Some(gain);
            playback.mute = Some(n == 1);
            let change = Change::Props(Serial(10 + index as u64), playback.id);
            catalog.replace_playbacks(Some(open.clone())).unwrap();
            recent.observe(&change, &catalog, n as u64 + 2);
        }
        catalog.replace_playbacks(Some(vec![])).unwrap();
        recent.observe(&Change::Removed(Serial(10), PlaybackId(1)), &catalog, 6);
        assert_eq!(
            recent
                .entries()
                .iter()
                .map(|e| (e.received, e.opening.0, e.gain, e.mute))
                .collect::<Vec<_>>(),
            [
                (4, 2, Some((0.25, 1.)), Some(false)),
                (3, 1, Some((0.5, 0.)), Some(true)),
                (2, 2, Some((1., 0.25)), Some(false)),
            ]
        );
        recent.withdraw(PlaybackId(2));
        assert_eq!(recent.entries().len(), 1);
        assert_eq!(recent.entries()[0].opening, PlaybackId(1));
    }

    #[test]
    fn unknown_gain_uncertain_identity_and_interruptions_break_continuity() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let props = Change::Props(Serial(7), PlaybackId(1));
        let identify = Change::Identified(Serial(7), PlaybackId(1));
        for (change, member, gain) in [
            (&props, Some(1), Some(1.)),
            (&props, Some(1), None),
            (&props, Some(1), Some(0.25)),
            (&identify, None, Some(0.25)),
            (&props, Some(1), Some(0.)),
            (&props, Some(2), Some(1.)),
            (&Change::Gap, None, None),
            (&props, Some(2), Some(0.25)),
            (&Change::Lost, None, None),
            (&props, Some(2), Some(0.5)),
            (&Change::Removed(Serial(7), PlaybackId(1)), None, None),
            (&props, Some(2), Some(1.)),
        ] {
            let mut p = sample(1, gain);
            p.identity = member.map(IdentityId);
            p.ceiling = gain;
            catalog.replace_playbacks(Some(vec![p])).unwrap();
            recent.observe(change, &catalog, 1);
        }
        assert!(recent.entries().is_empty());
    }

    #[test]
    fn retains_only_the_newest_two_hundred_changes() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        for n in 0..=205 {
            catalog
                .replace_playbacks(Some(vec![sample(1, Some(n as f64))]))
                .unwrap();
            recent.observe(&Change::Props(Serial(1), PlaybackId(1)), &catalog, n);
        }
        let entries = recent.entries();
        assert_eq!(entries.len(), 200);
        assert_eq!((entries[0].received, entries[199].received), (205, 6));
        assert_eq!(demo_entries().len(), 200);
    }

    fn props(
        recent: &mut Recent,
        catalog: &mut Catalog,
        received: u64,
        gain: Option<f64>,
        ceiling: Option<f64>,
    ) {
        let mut p = sample(1, gain);
        p.ceiling = ceiling;
        catalog.replace_playbacks(Some(vec![p])).unwrap();
        recent.observe(&Change::Props(Serial(7), PlaybackId(1)), catalog, received);
    }

    #[test]
    fn fast_round_trip_survives_one_frame_without_a_gain_or_another_opening() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        let mut open = vec![sample(1, None), sample(2, Some(1.))];
        open[0].ceiling = Some(10.);
        open[1].ceiling = Some(0.);
        catalog.replace_playbacks(Some(open.clone())).unwrap();
        recent.observe(&Change::Ready, &catalog, 1);
        for (n, (index, ceiling)) in [(0, 0.5), (1, 0.25), (0, 10.)].into_iter().enumerate() {
            open[index].ceiling = Some(ceiling);
            catalog.replace_playbacks(Some(open.clone())).unwrap();
            recent.observe(
                &Change::Props(Serial(index as u64 + 7), open[index].id),
                &catalog,
                n as u64 + 2,
            );
        }
        let rows = recent.entries();
        assert!(rows.iter().all(|e| e.gain.is_none()));
        assert_eq!(
            rows.iter()
                .map(|e| (e.received, e.opening.0, e.ceiling))
                .collect::<Vec<_>>(),
            [
                (4, 1, Some((0.5, 10.))),
                (3, 2, Some((0., 0.25))),
                (2, 1, Some((10., 0.5)))
            ]
        );
        recent.withdraw(PlaybackId(1));
        assert_eq!(recent.entries(), [rows[1].clone()]);
    }

    #[test]
    fn missing_fields_break_only_their_own_continuity_and_state_does_not_sample() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 1, Some(1.), Some(10.));
        props(&mut recent, &mut catalog, 2, Some(0.), None);
        props(&mut recent, &mut catalog, 3, None, Some(0.5));
        props(&mut recent, &mut catalog, 4, Some(1.), Some(0.));
        // Even if the supplied projection differs, a state event is never a reading.
        catalog
            .replace_playbacks(Some(vec![sample(1, Some(0.1))]))
            .unwrap();
        recent.observe(&Change::State(Serial(7), PlaybackId(1)), &catalog, 5);
        props(&mut recent, &mut catalog, 6, Some(0.25), Some(10.));
        props(&mut recent, &mut catalog, 7, Some(0.25), Some(10.));
        assert_eq!(
            recent
                .entries()
                .iter()
                .map(|e| (e.received, e.gain, e.ceiling))
                .collect::<Vec<_>>(),
            [
                (6, Some((1., 0.25)), Some((0., 10.))),
                (4, None, Some((0.5, 0.))),
                (2, Some((1., 0.)), None)
            ]
        );
    }

    #[test]
    fn retention_expires_half_a_pair_without_losing_or_duplicating_the_other_half() {
        let mut catalog = catalog();
        let mut recent = Recent::default();
        props(&mut recent, &mut catalog, 0, Some(0.), Some(0.));
        for n in 1..=200 {
            props(&mut recent, &mut catalog, n, Some(n as f64), Some(n as f64));
        }
        assert_eq!(recent.entries().len(), 200);
        for n in 201..=400 {
            props(&mut recent, &mut catalog, n, Some(200.), Some(n as f64));
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 400);
        assert!(rows.windows(2).all(|p| p[0].received == p[1].received + 1));
        assert!(
            rows[..200]
                .iter()
                .all(|e| e.gain.is_none() && e.ceiling.is_some())
        );
        assert!(
            rows[200..]
                .iter()
                .all(|e| e.gain.is_some() && e.ceiling.is_none())
        );
        props(&mut recent, &mut catalog, 401, Some(201.), Some(401.));
        let rows = recent.entries();
        assert_eq!(rows.len(), 399);
        assert_eq!(
            (rows[0].gain, rows[0].ceiling),
            (Some((200., 201.)), Some((400., 401.)))
        );
        assert_eq!(rows.iter().filter(|e| e.gain.is_some()).count(), 200);
        assert_eq!(rows.iter().filter(|e| e.ceiling.is_some()).count(), 200);
        assert!(!rows.iter().any(|e| [1, 201].contains(&e.received)));
        for n in 402..=601 {
            props(&mut recent, &mut catalog, n, Some(n as f64), Some(401.));
        }
        let rows = recent.entries();
        assert_eq!(rows.len(), 400);
        assert_eq!(rows[200].received, 401);
        assert_eq!(rows[200].gain, None);
        assert_eq!(rows[200].ceiling, Some((400., 401.)));
    }
}
