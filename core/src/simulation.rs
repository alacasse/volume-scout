//! One hypothetical gain restoration per trial. No audio or storage access.
//! Neither a low gain nor recognition of an application establishes an incident.

use crate::{Catalog, Playback, PlaybackId, RestorationScope};

/// A specific scalar gain change, never a mute or channel adjustment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GainChange {
    pub playback: PlaybackId,
    pub received: u64,
}

/// Synthetic evidence about the trigger. The affected playback can belong
/// to any application. No version, authorship or intent comes from its name.
#[derive(Default)]
pub struct SimulatedCodexDictation {
    pub affected_build_confirmed: bool,
    pub applied: Option<(u64, GainChange)>,
    pub clean_end: Option<u64>,
}

impl SimulatedCodexDictation {
    /// Match the applied effect and clean end by episode number. This
    /// strategy can be omitted without changing the product decision.
    pub fn confirmed_effect(self) -> Option<GainChange> {
        let (episode, change) = self.applied?;
        (self.affected_build_confirmed && self.clean_end == Some(episode)).then_some(change)
    }
}

/// Assumptions for the entire episode through the decision, unavailable
/// from playback observations alone. Unknowns default to abstention.
#[derive(Default)]
pub struct SimulatedConditions {
    pub opted_in: bool,
    pub continuous: bool,
    pub isolated_to_opening: bool,
    pub no_user_gesture: bool,
    pub no_competing_episode: bool,
}

/// A counterfactual outcome for one opening's scalar gain.
#[derive(Debug, PartialEq)]
pub struct WouldRestore {
    pub playback: PlaybackId,
    pub gain: f64,
}

/// Additional observations outside the catalog, for comparing the
/// reference and changed readings. No effective gain is inferred.
#[derive(Default, PartialEq)]
pub struct MixingControls {
    pub floor: Option<f64>,
    pub locked: Option<bool>,
    pub soft_mute: Option<bool>,
    pub soft_channels: Option<Vec<f64>>,
}

/// Facts from one accepted transition. Supply the channel map only for a
/// valid Props reading. Other transitions still count.
pub struct Step<'a> {
    pub epoch: u64,
    pub received: u64,
    pub props: Option<PlaybackId>,
    pub channel_map: Option<&'a [String]>,
    pub controls: MixingControls,
}

/// Follow one opening from its pre-incident live Props through the decision.
/// Any additional target reading or visibility break cancels this narrow trial.
pub struct GainTrial {
    base: f64,
    expected: Playback,
    map: Vec<String>,
    controls: MixingControls,
    epoch: u64,
    last: u64,
    change: Option<GainChange>,
    cancelled: bool,
}

impl GainTrial {
    /// Start at the reference transition, after inventory discovery.
    pub fn start(catalog: &Catalog, step: Step<'_>) -> Option<Self> {
        let reference = catalog.playback(step.props?)?;
        let gain = reference.gain?;
        let map = step.channel_map?;
        if !gain.is_finite()
            || gain < 0.0
            || step.controls.locked == Some(true)
            || reference.mute.is_none()
            || matches!(reference.scope, Some(RestorationScope::Shared(_)))
            || map.is_empty()
            || reference.channels.as_ref()?.len() != map.len()
        {
            return None;
        }
        Some(Self {
            base: gain,
            expected: reference.clone(),
            map: map.to_vec(),
            controls: step.controls,
            epoch: step.epoch,
            last: step.received,
            change: None,
            cancelled: false,
        })
    }

    /// Feed every accepted transition in order with its current projection.
    pub fn observe(&mut self, catalog: &Catalog, step: Step<'_>) {
        let id = self.expected.id;
        let Some(current) = catalog.playback(id) else {
            self.cancelled = true;
            return;
        };
        self.cancelled |=
            self.epoch != step.epoch || self.last.checked_add(1) != Some(step.received);
        self.last = step.received;
        if step.props == Some(id) {
            self.cancelled |= self.change.is_some()
                || step.channel_map != Some(&self.map)
                || step.controls != self.controls
                || !current
                    .gain
                    .is_some_and(|now| now >= 0.0 && now < self.base);
            self.expected.gain = current.gain;
            self.change = Some(GainChange {
                playback: id,
                received: step.received,
            });
        }
        // Only gain may change. This also checks the ceiling and detects
        // identification changes that invalidate a measurement.
        self.cancelled |= current != &self.expected;
    }

    /// Decide once at the engine's current reception number. A trailing
    /// transition still awaiting observation invalidates this decision.
    pub fn finish(
        &mut self,
        catalog: &Catalog,
        received: u64,
        effect: Option<GainChange>,
        conditions: &SimulatedConditions,
    ) -> Option<WouldRestore> {
        if std::mem::replace(&mut self.cancelled, true)
            || self.last != received
            || self.change? != effect?
            || catalog.playback(self.expected.id) != Some(&self.expected)
            || !conditions.opted_in
            || !conditions.continuous
            || !conditions.isolated_to_opening
            || !conditions.no_user_gesture
            || !conditions.no_competing_episode
        {
            return None;
        }
        Some(WouldRestore {
            playback: self.expected.id,
            gain: self.base,
        })
    }
}
