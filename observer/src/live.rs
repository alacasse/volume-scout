//! Project a single ordered audio source into the catalog.
use crate::{Epoch, Event, Identity, Levels, PlaybackObservation, StreamId};
use audio_engine::{Connections, Coverage, Engine, Inventory, Opening, OpeningId, Transition};
use std::collections::HashMap;
use volume_scout_core::{Catalog, IdentityId, Playback, PlaybackId};

/// Product evidence only. The engine owns membership of the inventory,
/// current levels, and the order in which openings appear.
#[derive(Default)]
struct Attribution {
    source: Option<Identity>,
    member: Option<IdentityId>,
    // Never transfer older measurements across contradictory evidence.
    discard_through: u64,
    // The last valid gain and ceiling can precede identification, and
    // they can belong to different readings. Never combine their fields.
    pending: Vec<(u64, Playback)>,
}

impl Attribution {
    fn reserved(&self) -> bool {
        self.source.as_ref().is_some_and(|s| s.reserved)
    }

    fn identify(&mut self, catalog: &mut Catalog, received: u64, source: &Identity) {
        if self.reserved() {
            return;
        }
        if source.reserved {
            *self = Self {
                source: Some(source.clone()),
                ..Self::default()
            };
            return;
        }
        let props = source.properties();
        let label = props
            .name
            .or(props.binary)
            .or(props.app_id)
            .unwrap_or_default();
        let member = catalog
            .discover(label, props, PlaybackObservation::APP_ID_SCOPE)
            .ok();

        let conflicts = |old: Option<&str>, new: Option<&str>| {
            old.filter(|v| !v.is_empty())
                .is_some_and(|v| new != Some(v))
        };
        if self.member.is_some() && self.member != member
            || self.source.as_ref().is_some_and(|old| {
                let old = old.properties();
                conflicts(old.app_id, props.app_id)
                    || conflicts(old.name, props.name)
                    || conflicts(old.binary, props.binary)
            })
        {
            self.discard_through = received;
            self.pending.clear();
        }
        self.member = member;
        self.source = Some(source.clone());
        if let Some(id) = member {
            for (received, mut sample) in self.pending.drain(..) {
                sample.identity = Some(id);
                sample.scope = source.scope();
                catalog.record_live(received, &sample);
            }
        }
        if let Some(key) = source.application_key() {
            catalog.unmask_live_application(&key);
        }
    }

    fn playback(&self, id: OpeningId, levels: &Levels) -> Playback {
        let mut sample = PlaybackObservation::from_validated(
            PlaybackId(id.number()),
            self.source.as_ref(),
            levels,
        )
        .playback;
        sample.identity = self.member;
        sample
    }

    fn measure(&mut self, catalog: &mut Catalog, id: OpeningId, received: u64, levels: &Levels) {
        if self.reserved() {
            return;
        }
        let sample = self.playback(id, levels);
        if self.member.is_some() {
            catalog.record_live(received, &sample);
        } else {
            // Keep at most two complete readings in reception order.
            let earlier = self.pending.drain(..).rev().find(|(_, old)| {
                (sample.gain.is_none() && old.gain.is_some())
                    || (sample.ceiling.is_none() && old.ceiling.is_some())
            });
            self.pending.extend(earlier);
            self.pending.push((received, sample));
        }
    }

    fn measurement<'a>(&self, opening: &'a Opening) -> Option<(u64, &'a Levels)> {
        opening
            .measurement
            .as_ref()
            .filter(|m| m.received > self.discard_through)
            .map(|m| (m.received, &m.levels))
    }

    fn project(&self, opening: &Opening) -> Option<Playback> {
        if self.reserved() {
            return None;
        }
        let levels = self.measurement(opening).map(|(_, levels)| levels);
        Some(self.playback(opening.id, levels.unwrap_or(&Levels::default())))
    }
}

/// Keep one tracker for the lifetime of the catalog returned by load_catalog.
/// Pass the same mutable catalog on each call, including after reconnects.
pub struct LivePlaybacks {
    engine: Engine,
    attribution: HashMap<OpeningId, Attribution>,
}

impl LivePlaybacks {
    /// Read the raw inventory at the last accepted transition. Technical
    /// players remain visible here even when excluded from the catalog.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    fn visible(&self, id: OpeningId) -> bool {
        !self.attribution.get(&id).is_some_and(Attribution::reserved)
    }

    fn visible_opening(&self, id: PlaybackId) -> Option<&Opening> {
        self.engine
            .openings()
            .iter()
            .find(|o| o.id.number() == id.0)
            .filter(|o| self.visible(o.id))
    }

    /// Current validated Props and their original reception number, even
    /// during discovery or before attribution. This does not establish a
    /// complete inventory or identify a sender. Technical players and
    /// measurements preceding contradictory identification are hidden.
    pub fn measurement(&self, id: PlaybackId) -> Option<(u64, &Levels)> {
        let opening = self.visible_opening(id)?;
        self.attribution
            .get(&opening.id)
            .unwrap_or(&Attribution::default())
            .measurement(opening)
    }

    /// Direct connections for a visible product opening, even before
    /// attribution. Technical players are hidden from this view.
    pub fn connections(&self, id: PlaybackId) -> Option<Connections> {
        let opening = self.visible_opening(id)?;
        let mut view = self.engine.connections(opening.id)?;
        view.destinations.retain(|d| {
            let visible = d.node.stream.is_none_or(|s| self.playback_id(s).is_some());
            if !visible && view.coverage == Coverage::Ready {
                view.coverage = Coverage::Partial;
            }
            visible
        });
        Some(view)
    }

    /// Look up a product opening even during discovery. Capture this before removal.
    pub fn playback_id(&self, stream: StreamId) -> Option<PlaybackId> {
        let id = self.engine.opening(stream)?.id;
        self.visible(id).then_some(PlaybackId(id.number()))
    }

    /// A gap, loss or tracker limit requires a fresh connection before Ready.
    pub fn disconnected(&self) -> bool {
        self.engine.inventory() == Inventory::Lost
    }

    /// Begin discovery. No inventory is authoritative before Ready.
    pub fn new(catalog: &mut Catalog, epoch: Epoch) -> Self {
        Self::publish(catalog, None);
        Self {
            engine: Engine::new(epoch),
            attribution: HashMap::new(),
        }
    }

    /// Only a fresh, higher epoch can restore visibility after a gap or loss.
    pub fn reconnect(&mut self, catalog: &mut Catalog, epoch: Epoch) {
        if self.engine.reconnect(epoch) {
            self.attribution.clear();
            Self::publish(catalog, None);
        }
    }

    fn publish(catalog: &mut Catalog, snapshot: Option<Vec<Playback>>) {
        catalog
            .replace_playbacks(snapshot)
            .unwrap_or_else(|e| unreachable!("distinct allocator-issued playback IDs: {e:?}"));
    }

    /// Pass the originating connection epoch even for Ready, Lost and Gap.
    /// Only an audio inventory gap belongs here. Never forward profile worker
    /// failures as audio gaps. Include reserved identity announcements so a
    /// pending technical player can be withdrawn before any attribution.
    pub fn audio_event(&mut self, catalog: &mut Catalog, epoch: Epoch, event: &Event) {
        self.apply(catalog, epoch, event);
    }

    /// Apply once, then read both the catalog and [`Self::engine`] before the
    /// next event. The returned facts include unassigned and technical players.
    pub fn apply(
        &mut self,
        catalog: &mut Catalog,
        epoch: Epoch,
        event: &Event,
    ) -> Option<Transition> {
        let transition = self.engine.apply(epoch, &event.raw())?;
        // Graph and state events change no catalog field.
        if matches!(
            transition.event,
            audio_engine::Event::State(..) | audio_engine::Event::Graph(_)
        ) {
            return Some(transition);
        }
        if let Some(id) = transition.opening {
            match (&transition.event, event) {
                (audio_engine::Event::Identified(..), Event::Identified(_, source)) => {
                    self.attribution.entry(id).or_default().identify(
                        catalog,
                        transition.received,
                        source,
                    );
                }
                (audio_engine::Event::Props(_, levels), _)
                    if levels.gain.is_some() || levels.ceiling.is_some() =>
                {
                    self.attribution.entry(id).or_default().measure(
                        catalog,
                        id,
                        transition.received,
                        levels,
                    );
                }
                (audio_engine::Event::Removed(_), _) => {
                    self.attribution.remove(&id);
                }
                _ => {}
            }
        }
        match self.engine.inventory() {
            Inventory::Discovering => {}
            Inventory::Lost => {
                self.attribution.clear();
                Self::publish(catalog, None);
            }
            Inventory::Ready => {
                let unknown = Attribution::default();
                let snapshot = self
                    .engine
                    .openings()
                    .iter()
                    .filter_map(|o| self.attribution.get(&o.id).unwrap_or(&unknown).project(o))
                    .collect();
                Self::publish(catalog, Some(snapshot));
            }
        }
        Some(transition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Serial;

    #[test]
    fn reserved_player_with_early_props_never_becomes_a_catalog_member() {
        let mut catalog = Catalog::new([]).unwrap();
        let key = volume_scout_core::ProfileKey::AppName("Game".into());
        catalog.restrict_profiles(Some(vec![key.clone()]));
        let epoch = Epoch(3);
        let stream = StreamId {
            epoch,
            serial: Serial(2),
        };
        let mut live = LivePlaybacks::new(&mut catalog, epoch);
        let player = Identity::new(None, Some("Game"), Some("pacat"), None).reserved_player();
        let levels = Levels {
            gain: Some(0.25),
            ..Default::default()
        };
        for event in [
            Event::Ready,
            Event::Added(stream),
            Event::Props(stream, levels.clone()),
            Event::Identified(stream, player),
            Event::Props(stream, levels),
            Event::Identified(
                stream,
                Identity::new(None, Some("Game"), Some("pacat"), None),
            ),
        ] {
            live.audio_event(&mut catalog, epoch, &event);
        }
        assert!(catalog.profile_masks().unwrap().contains(&key));
        assert_eq!(catalog.applications().count(), 0);
        assert_eq!(catalog.unattributed(), Some([].as_slice()));
    }
}
