//! Ordered playback events from a single audio owner. No backend or UI setup.
use crate::{Epoch, Event, Identity, Levels, PlaybackIds, PlaybackObservation, StreamId};
use volume_scout_core::{Catalog, Playback, PlaybackId};

const MAX_OPEN: usize = 256;

#[derive(PartialEq, Eq)]
enum Connection {
    Discovering,
    Ready,
    Disconnected,
}

struct Opening {
    stream: StreamId,
    source: Option<Identity>,
    current: Playback,
    // Retain the last measured gain if identification trails Props, even
    // if an intervening read no longer supplies a current gain.
    pending: Option<(u64, Playback)>,
}

impl Opening {
    fn identify(&mut self, catalog: &mut Catalog, source: &Identity) {
        let observed = PlaybackObservation::new(self.current.id, Some(source), &Levels::default());
        let props = observed.properties;
        let label = props
            .name
            .or(props.binary)
            .or(props.app_id)
            .unwrap_or_default();
        let member = catalog
            .discover(label, props, PlaybackObservation::APP_ID_SCOPE)
            .ok();

        // Additional evidence may resolve a pending opening. Never transfer
        // readings from a different member or a contradictory source.
        let conflicts = |old: Option<&str>, new: Option<&str>| {
            old.filter(|v| !v.is_empty())
                .is_some_and(|v| new != Some(v))
        };
        if self.current.identity.is_some() && self.current.identity != member
            || self.source.as_ref().is_some_and(|old| {
                let old = old.properties();
                conflicts(old.app_id, props.app_id)
                    || conflicts(old.name, props.name)
                    || conflicts(old.binary, props.binary)
            })
        {
            self.current = observed.playback;
            self.pending = None;
        } else {
            self.current.scope = observed.playback.scope;
        }
        self.current.identity = member;
        self.source = Some(source.clone());
        if let Some(id) = member
            && let Some((received, mut sample)) = self.pending.take()
        {
            sample.identity = Some(id);
            sample.scope.clone_from(&self.current.scope);
            catalog.record_live(received, &sample);
        }
    }

    fn measure(&mut self, catalog: &mut Catalog, received: u64, levels: &Levels) {
        let mut sample =
            PlaybackObservation::new(self.current.id, self.source.as_ref(), levels).playback;
        sample.identity = self.current.identity;
        if sample.gain.is_some() {
            if sample.identity.is_some() {
                catalog.record_live(received, &sample);
            } else {
                self.pending = Some((received, sample.clone()));
            }
        }
        self.current = sample;
    }
}

/// Keep one tracker for the lifetime of the catalog returned by load_catalog.
/// Pass the same mutable catalog on each call, including after reconnects.
pub struct LivePlaybacks {
    epoch: Epoch,
    connection: Connection,
    ids: PlaybackIds,
    open: Vec<Opening>,
    received: u64,
}

impl LivePlaybacks {
    /// Look up an opening even during discovery. Capture this before removal.
    pub fn playback_id(&self, stream: StreamId) -> Option<PlaybackId> {
        self.open
            .iter()
            .find(|s| s.stream == stream)
            .map(|s| s.current.id)
    }

    /// A gap, loss or tracker limit requires a fresh connection before Ready.
    pub fn disconnected(&self) -> bool {
        self.connection == Connection::Disconnected
    }

    /// Begin discovery. No inventory is authoritative before Ready.
    pub fn new(catalog: &mut Catalog, epoch: Epoch) -> Self {
        Self::publish(catalog, None);
        Self {
            epoch,
            connection: Connection::Discovering,
            ids: PlaybackIds::default(),
            open: Vec::new(),
            received: 0,
        }
    }

    /// Only a fresh, higher epoch can restore visibility after a gap or loss.
    pub fn reconnect(&mut self, catalog: &mut Catalog, epoch: Epoch) {
        if epoch.0 > self.epoch.0 {
            self.invalidate(catalog);
            self.epoch = epoch;
            self.connection = Connection::Discovering;
        }
    }

    fn invalidate(&mut self, catalog: &mut Catalog) {
        self.connection = Connection::Disconnected;
        self.open.clear();
        self.ids.clear();
        Self::publish(catalog, None);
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
        if epoch != self.epoch || self.connection == Connection::Disconnected {
            return;
        }
        match event {
            Event::Gap | Event::Lost => return self.invalidate(catalog),
            Event::Ready => self.connection = Connection::Ready,
            Event::Added(stream) => {
                if stream.epoch != epoch {
                    return;
                }
                if self.open.len() >= MAX_OPEN || self.open.iter().any(|s| s.stream == *stream) {
                    return self.invalidate(catalog);
                }
                let Some(id) = self.ids.id_for(*stream) else {
                    return self.invalidate(catalog);
                };
                self.open.push(Opening {
                    stream: *stream,
                    source: None,
                    current: PlaybackObservation::new(id, None, &Levels::default()).playback,
                    pending: None,
                });
            }
            Event::Identified(stream, source) if !source.reserved => {
                let Some(opening) = self.open.iter_mut().find(|s| s.stream == *stream) else {
                    return;
                };
                opening.identify(catalog, source);
                if let Some(key) = source.application_key() {
                    catalog.unmask_live_application(&key);
                }
            }
            Event::Props(stream, levels) => {
                let Some(opening) = self.open.iter_mut().find(|s| s.stream == *stream) else {
                    return;
                };
                let Some(next) = self.received.checked_add(1) else {
                    return self.invalidate(catalog);
                };
                self.received = next;
                opening.measure(catalog, next, levels);
            }
            // A late reserved-player announcement withdraws the pending opening.
            Event::Identified(stream, _) | Event::Removed(stream) => {
                let Some(index) = self.open.iter().position(|s| s.stream == *stream) else {
                    return;
                };
                self.open.remove(index);
                self.ids.release(*stream);
            }
        }
        if self.connection == Connection::Ready {
            Self::publish(
                catalog,
                Some(self.open.iter().map(|s| s.current.clone()).collect()),
            );
        }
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
