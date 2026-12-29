//! Compare successive measurement receptions without inferring a source,
//! a speaker assignment, or an audible effect.

use crate::{Epoch, Levels};
use std::sync::Arc;
use volume_scout_core::PlaybackId;

/// A complete reading as received, scoped to its observation session.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub epoch: Epoch,
    pub opening: PlaybackId,
    pub received: u64,
    /// Validated fields of this reception only, including missing values.
    pub levels: Levels,
}

/// How one field compares with the immediately preceding reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldChange {
    /// Still unavailable, or unavailable at the first reading.
    Unknown,
    /// First known value for this field.
    Baseline,
    /// Two consecutive known values agree.
    Unchanged,
    /// Two consecutive known values differ.
    Changed,
    /// A previously available field is missing at this reception.
    Interrupted,
    /// First new reference after an interruption. No change is inferred.
    Resumed,
}

/// Evidence for one reception, including repetitions and partial readings.
/// A permutation may change the map, the ordered values, or both. Compare
/// the labels alongside each vector before making any positional claim.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    /// The preceding reading, even if some or all fields were missing.
    pub before: Option<Arc<Reading>>,
    pub after: Arc<Reading>,
    pub gain: FieldChange,
    pub ceiling: FieldChange,
    pub mute: FieldChange,
    /// Ordinary channel levels in backend order, independent of the map.
    pub channels: FieldChange,
    /// Position labels in backend order, without guessing missing positions.
    pub map: FieldChange,
}

/// One continuous run of measurements for one opening in one session.
///
/// Feed every accepted Props reading in reception order, including repeats
/// and readings with missing fields. Other events need no call. Discard
/// this series on closure, loss of visibility, a possibly missed reading,
/// a change of attribution context or the start of a new session. A graph
/// coverage change by itself does not break measurement continuity.
///
/// Only the latest reading is retained. Clients own any history, filtering
/// and withdrawal of technical players.
#[derive(Debug, Default)]
pub struct ReadingSeries {
    last: Option<Arc<Reading>>,
    gain_seen: bool,
    ceiling_seen: bool,
    mute_seen: bool,
    channels_seen: bool,
    map_seen: bool,
}

impl ReadingSeries {
    /// Reject a different epoch or opening and non-increasing reception
    /// numbers without changing the reference. Reception numbers need not
    /// be consecutive because other events share the same sequence.
    ///
    /// ```
    /// use volume_scout_core::PlaybackId;
    /// use volume_scout_observer::{Epoch, FieldChange, Levels, ReadingSeries};
    ///
    /// let mut series = ReadingSeries::default();
    /// let reading = |gain| Levels { gain, ..Levels::default() };
    /// let mut observe = |n, gain| {
    ///     series.observe(Epoch(1), PlaybackId(3), n, &reading(gain)).unwrap()
    /// };
    /// assert_eq!(observe(41, Some(1.0)).gain, FieldChange::Baseline);
    /// assert_eq!(observe(42, Some(0.25)).gain, FieldChange::Changed);
    /// assert_eq!(observe(43, Some(0.25)).gain, FieldChange::Unchanged);
    /// assert_eq!(observe(44, None).gain, FieldChange::Interrupted);
    /// let step = observe(45, Some(1.0));
    /// assert_eq!(step.gain, FieldChange::Resumed);
    /// assert_eq!(step.before.unwrap().received, 44);
    /// ```
    pub fn observe(
        &mut self,
        epoch: Epoch,
        opening: PlaybackId,
        received: u64,
        levels: &Levels,
    ) -> Option<Comparison> {
        if self.last.as_ref().is_some_and(|last| {
            last.epoch != epoch || last.opening != opening || received <= last.received
        }) {
            return None;
        }
        let after = Arc::new(Reading {
            epoch,
            opening,
            received,
            levels: levels.validated(),
        });
        let before = self.last.replace(Arc::clone(&after));
        let previous = before.as_ref().map(|r| &r.levels);
        let current = &after.levels;
        Some(Comparison {
            gain: compare(
                &mut self.gain_seen,
                previous.and_then(|l| l.gain),
                current.gain,
            ),
            ceiling: compare(
                &mut self.ceiling_seen,
                previous.and_then(|l| l.ceiling),
                current.ceiling,
            ),
            mute: compare(
                &mut self.mute_seen,
                previous.and_then(|l| l.mute),
                current.mute,
            ),
            channels: compare(
                &mut self.channels_seen,
                previous.and_then(|l| l.channels.as_deref()),
                current.channels.as_deref(),
            ),
            map: compare(
                &mut self.map_seen,
                previous.and_then(|l| l.map.as_deref()),
                current.map.as_deref(),
            ),
            before,
            after,
        })
    }
}

fn compare<T: PartialEq>(seen: &mut bool, previous: Option<T>, current: Option<T>) -> FieldChange {
    match (previous, current) {
        (None, None) => FieldChange::Unknown,
        (Some(_), None) => FieldChange::Interrupted,
        (None, Some(_)) if *seen => FieldChange::Resumed,
        (None, Some(_)) => {
            *seen = true;
            FieldChange::Baseline
        }
        (Some(a), Some(b)) if a == b => FieldChange::Unchanged,
        (Some(_), Some(_)) => FieldChange::Changed,
    }
}
