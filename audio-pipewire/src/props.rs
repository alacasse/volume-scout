//! Decode one self-contained mixing observation. Never retain unselected
//! controls, strings or values from a previous callback.
use audio_engine::Levels;
use pipewire::spa::{pod::Pod, sys, utils::SpaTypes};

const MAX_PROPERTIES: usize = 128;
const MAX_PAIRS: usize = 128;
const MAX_PARAMS_BYTES: u32 = 64 * 1024;

// A repeated key makes only that field ambiguous, even if one copy is invalid.
#[derive(Default)]
enum Field<'a> {
    #[default]
    Absent,
    One(&'a Pod),
    Ambiguous,
}

impl<'a> Field<'a> {
    fn add(&mut self, pod: &'a Pod) {
        *self = match self {
            Self::Absent => Self::One(pod),
            _ => Self::Ambiguous,
        };
    }

    fn read<T>(&self, invalid: &mut bool, decode: impl FnOnce(&Pod) -> Option<T>) -> Option<T> {
        let value = match self {
            Self::Absent => return None,
            Self::One(pod) => decode(pod),
            Self::Ambiguous => None,
        };
        *invalid |= value.is_none();
        value
    }
}

fn scalar(pod: &Pod) -> Option<f64> {
    (pod.size() == 4)
        .then(|| pod.get_float().ok().map(f64::from))
        .flatten()
}

fn flag(pod: &Pod) -> Option<bool> {
    (pod.size() == 4).then(|| pod.get_bool().ok()).flatten()
}

// A SPA array contains a child size/type header followed by packed values,
// without per-element padding. Check the layout before allocating or reading.
fn array<T>(pod: &Pod, kind: u32, decode: impl Fn([u8; 4]) -> T) -> Option<Vec<T>> {
    if !pod.is_array() || !(8..=8 + 64 * 4).contains(&pod.size()) {
        return None;
    }
    let body = &pod.as_bytes()[8..];
    if body[..4] != 4u32.to_ne_bytes() || body[4..8] != kind.to_ne_bytes() {
        return None;
    }
    let (values, tail) = body[8..].as_chunks::<4>();
    tail.is_empty()
        .then(|| values.iter().copied().map(decode).collect())
}

fn volumes(pod: &Pod) -> Option<Vec<f64>> {
    array(pod, sys::SPA_TYPE_Float, |v| {
        f64::from(f32::from_ne_bytes(v))
    })
}

#[derive(Default)]
struct Limits<'a> {
    ceiling: Field<'a>,
    floor: Field<'a>,
    locked: Field<'a>,
}

impl<'a> Limits<'a> {
    // SPA_PROP_params is a flat Struct of alternating string keys and Pods.
    // Unknown values may be nested or large. Skip them without deserializing.
    fn parse(pod: &'a Pod, invalid: &mut bool) -> Option<Self> {
        if pod.size() > MAX_PARAMS_BYTES {
            return None;
        }
        let mut fields = pod.as_struct().ok()?.fields();
        // A truncated child can also end the SPA iterator. Require all
        // declared bytes to be accounted for, including alignment.
        let mut remaining = pod.size() as usize;
        let mut limits = Self::default();
        for _ in 0..MAX_PAIRS {
            let Some(key) = fields.next() else {
                return (remaining == 0).then_some(limits);
            };
            remaining = remaining.checked_sub(key.as_bytes().len().next_multiple_of(8))?;
            let value = fields.next();
            if let Some(value) = value {
                remaining = remaining.checked_sub(value.as_bytes().len().next_multiple_of(8))?;
            }
            // A malformed C string may still alias a selected key. Mark
            // that field ambiguous even if a second copy looks well formed.
            if key.type_() != SpaTypes::String {
                *invalid = true;
                continue;
            }
            let bytes = &key.as_bytes()[8..];
            let name = bytes.split(|&b| b == 0).next()?;
            let valid = !name.is_empty()
                && name.len() + 1 == bytes.len()
                && std::str::from_utf8(name).is_ok();
            *invalid |= !valid || value.is_none();
            let field = match name {
                b"channelmix.max-volume" => &mut limits.ceiling,
                b"channelmix.min-volume" => &mut limits.floor,
                b"channelmix.lock-volumes" => &mut limits.locked,
                _ => continue,
            };
            if let Some(value) = value.filter(|_| valid) {
                field.add(value);
            } else {
                *field = Field::Ambiguous;
            }
        }
        // An unexamined suffix could contain another copy of any key.
        (remaining == 0).then_some(limits)
    }

    fn present(&self) -> bool {
        !matches!(
            (&self.ceiling, &self.floor, &self.locked),
            (Field::Absent, Field::Absent, Field::Absent)
        )
    }
}

fn invalid() -> Levels {
    Levels {
        invalid: true,
        ..Default::default()
    }
}

/// The subscription's index and next are enumeration cursors, not object
/// identities or batch delimiters. The same mixer can arrive at 0 -> 1 on
/// discovery and repeatedly at 31 -> 32 on updates with the same sequence.
/// Classify each object by its own fields, independent of position. A filter
/// with only unrelated parameters contributes no reading, in either order.
pub(super) fn measurement(_index: u32, _next: u32, pod: Option<&Pod>) -> Option<Levels> {
    let Some(pod) = pod else {
        return Some(Levels::default());
    };
    let Ok(object) = pod.as_object() else {
        return Some(invalid());
    };
    if object.type_() != SpaTypes::ObjectParamProps {
        return Some(invalid());
    }
    let mut gain = Field::Absent;
    let mut mute = Field::Absent;
    let mut channels = Field::Absent;
    let mut map = Field::Absent;
    let mut soft_mute = Field::Absent;
    let mut soft_channels = Field::Absent;
    let mut params = Field::Absent;
    let mut mixing = false;
    let mut auxiliary = false;
    // The object body begins with the object type and id, then each
    // property consists of key, flags and its aligned value Pod.
    let mut consumed = 8;
    for (i, prop) in object.props().enumerate() {
        if i == MAX_PROPERTIES {
            return Some(invalid());
        }
        consumed += 8 + prop.value().as_bytes().len().next_multiple_of(8);
        let field = match prop.key().0 {
            sys::SPA_PROP_volume => &mut gain,
            sys::SPA_PROP_mute => &mut mute,
            sys::SPA_PROP_channelVolumes => &mut channels,
            sys::SPA_PROP_channelMap => &mut map,
            sys::SPA_PROP_softMute => &mut soft_mute,
            sys::SPA_PROP_softVolumes => &mut soft_channels,
            sys::SPA_PROP_params => {
                params.add(prop.value());
                auxiliary |= prop.value().size() != 0;
                continue;
            }
            _ => {
                auxiliary = true;
                continue;
            }
        };
        mixing = true;
        field.add(prop.value());
    }
    if consumed != pod.size() as usize {
        return Some(invalid());
    }
    let mut bad = false;
    let limits = match params {
        Field::One(pod) => Limits::parse(pod, &mut bad).unwrap_or_else(|| {
            bad = true;
            Limits::default()
        }),
        Field::Ambiguous => {
            bad = true;
            Limits::default()
        }
        Field::Absent => Limits::default(),
    };
    // Skip a nonempty, structurally valid block of unselected controls
    // (e.g. filter parameters or monitorMute). An empty reading still
    // clears all fields. Malformed parameters cannot prove a filter.
    if auxiliary && !bad && !mixing && !limits.present() {
        return None;
    }
    let positions = map.read(&mut bad, |p| {
        array(p, sys::SPA_TYPE_Id, |v| u32::from_ne_bytes(v).to_string())
    });
    let map_bad = !matches!(map, Field::Absent) && positions.is_none();
    // Empty maps and software arrays are routinely reported for a stream
    // without these controls. Neither supplies a zero or an inferred layout.
    Some(Levels {
        gain: gain.read(&mut bad, scalar),
        mute: mute.read(&mut bad, flag),
        map: positions.filter(|v| !v.is_empty()),
        channels: channels.read(&mut bad, volumes).filter(|_| !map_bad),
        soft_channels: soft_channels
            .read(&mut bad, volumes)
            .filter(|v| !map_bad && !v.is_empty()),
        soft_mute: soft_mute.read(&mut bad, flag),
        ceiling: limits.ceiling.read(&mut bad, scalar),
        floor: limits.floor.read(&mut bad, scalar),
        locked: limits.locked.read(&mut bad, flag),
        invalid: bad,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipewire::spa::pod::{Object, Property, serialize::PodSerializer};
    use pipewire::spa::{
        pod::{Value, ValueArray},
        utils::Id,
    };
    use std::io::Cursor;

    fn measurement(pod: &Pod) -> Levels {
        super::measurement(0, 1, Some(pod)).unwrap()
    }

    fn props(gain: Option<f32>, channels: Vec<f32>, map: Option<Value>) -> Vec<u8> {
        let mut properties = vec![
            Property::new(sys::SPA_PROP_mute, Value::Bool(true)),
            Property::new(
                sys::SPA_PROP_channelVolumes,
                Value::ValueArray(ValueArray::Float(channels)),
            ),
        ];
        if let Some(gain) = gain {
            properties.push(Property::new(sys::SPA_PROP_volume, Value::Float(gain)));
        }
        if let Some(map) = map {
            properties.push(Property::new(sys::SPA_PROP_channelMap, map));
        }
        encode(properties)
    }

    fn encode(properties: Vec<Property>) -> Vec<u8> {
        let object = Value::Object(Object {
            type_: sys::SPA_TYPE_OBJECT_Props,
            id: sys::SPA_PARAM_Props,
            properties,
        });
        PodSerializer::serialize(Cursor::new(Vec::new()), &object)
            .unwrap()
            .0
            .into_inner()
    }

    fn positions(ids: Vec<Id>) -> Value {
        Value::ValueArray(ValueArray::Id(ids))
    }

    #[test]
    fn invalid_channel_map_discards_only_channel_levels() {
        for map in [
            positions(vec![Id(2); 65]),
            Value::ValueArray(ValueArray::Float(vec![0.5, 0.125])),
            Value::Bool(false),
        ] {
            let bytes = props(Some(0.25), vec![0.5, 0.125], Some(map));
            let levels = measurement(Pod::from_bytes(&bytes).unwrap());
            assert!(levels.invalid);
            assert_eq!(levels.validated(), levels);
            assert_eq!(levels.gain, Some(0.25));
            assert_eq!(levels.mute, Some(true));
            assert_eq!(levels.channels, None);
        }
    }

    #[test]
    fn mono_zero_gain_and_mute_are_independent_of_channel_level() {
        let bytes = props(Some(0.0), vec![0.125], Some(positions(vec![Id(2)])));
        let levels = measurement(Pod::from_bytes(&bytes).unwrap());
        assert_eq!(levels.gain, Some(0.0));
        assert_eq!(levels.mute, Some(true));
        assert_eq!(levels.channels, Some(vec![0.125]));
        assert_eq!(levels.map, Some(vec!["2".into()]));
    }

    #[test]
    fn stereo_without_gain_preserves_order_even_without_positions() {
        for map in [None, Some(vec![]), Some(vec![Id(3), Id(4)])] {
            let bytes = props(None, vec![0.5, 0.125], map.clone().map(positions));
            let pod = Pod::from_bytes(&bytes).unwrap();
            let levels = measurement(pod);
            assert_eq!(levels.validated(), levels);
            assert_eq!(
                levels.map,
                map.filter(|ids| !ids.is_empty())
                    .map(|ids| ids.into_iter().map(|id| id.0.to_string()).collect())
            );
            assert_eq!(levels.gain, None);
            assert_eq!(levels.mute, Some(true));
            assert_eq!(levels.channels, Some(vec![0.5, 0.125]));
        }
    }

    fn params(fields: Vec<Value>) -> Property {
        Property::new(sys::SPA_PROP_params, Value::Struct(fields))
    }

    fn key(name: &str) -> Value {
        Value::String(name.into())
    }

    fn floats(values: Vec<f32>) -> Value {
        Value::ValueArray(ValueArray::Float(values))
    }

    #[test]
    fn filter_and_mixer_in_either_order_only_publish_the_mixer() {
        let filter = encode(vec![params(vec![
            key("stage:Mult"),
            Value::Float(0.125),
            key("stage:channelmix.max-volume"),
            Value::Float(0.25),
        ])]);
        let mixer = encode(vec![
            Property::new(sys::SPA_PROP_volume, Value::Float(1.)),
            params(vec![key("channelmix.max-volume"), Value::Float(10.)]),
        ]);
        for order in [[&filter, &mixer], [&mixer, &filter]] {
            for base in [0, 31] {
                let readings: Vec<_> = order
                    .iter()
                    .zip(base..)
                    .filter_map(|(bytes, index)| {
                        super::measurement(index, index + 1, Pod::from_bytes(bytes))
                    })
                    .collect();
                assert_eq!(
                    readings,
                    [Levels {
                        gain: Some(1.),
                        ceiling: Some(10.),
                        ..Default::default()
                    }]
                );
            }
        }
        // The cursor may repeat across updates. No merging, deduplication
        // or fallback to a previous field when a new reading omits it.
        let limit = encode(vec![params(vec![
            key("channelmix.max-volume"),
            Value::Float(0.5),
        ])]);
        for bytes in [&mixer, &limit, &limit] {
            let levels = super::measurement(31, 32, Pod::from_bytes(bytes)).unwrap();
            if bytes == &limit {
                assert_eq!(
                    levels,
                    Levels {
                        ceiling: Some(0.5),
                        ..Default::default()
                    }
                );
            }
        }
        assert_eq!(super::measurement(31, 32, None), Some(Levels::default()));
    }

    #[test]
    fn soft_controls_and_mixing_limits_are_independent_of_gain_and_mute() {
        let bytes = encode(vec![
            Property::new(sys::SPA_PROP_channelMap, positions(vec![Id(4), Id(3)])),
            Property::new(sys::SPA_PROP_channelVolumes, floats(vec![1., 0.25])),
            Property::new(sys::SPA_PROP_softVolumes, floats(vec![0., 0.5])),
            Property::new(sys::SPA_PROP_softMute, Value::Bool(true)),
            Property::new(sys::SPA_PROP_mute, Value::Bool(false)),
            params(vec![
                key("channelmix.lock-volumes"),
                Value::Bool(false),
                key("ignored"),
                Value::Struct(vec![key("channelmix.max-volume"), Value::Float(1.)]),
                key("channelmix.min-volume"),
                Value::Float(0.),
                key("channelmix.max-volume"),
                Value::Float(10.),
            ]),
        ]);
        let levels = measurement(Pod::from_bytes(&bytes).unwrap());
        assert_eq!(
            levels.validated(),
            Levels {
                gain: None,
                ceiling: Some(10.),
                floor: Some(0.),
                locked: Some(false),
                channels: Some(vec![1., 0.25]),
                soft_channels: Some(vec![0., 0.5]),
                mute: Some(false),
                soft_mute: Some(true),
                map: Some(vec!["4".into(), "3".into()]),
                invalid: false
            }
        );
    }

    #[test]
    fn malformed_or_ambiguous_fields_do_not_erase_other_controls() {
        let bytes = encode(vec![
            Property::new(sys::SPA_PROP_volume, Value::Float(0.25)),
            Property::new(sys::SPA_PROP_mute, Value::Bool(false)),
            Property::new(sys::SPA_PROP_mute, Value::Bool(true)),
            Property::new(sys::SPA_PROP_softMute, Value::Int(0)),
            Property::new(sys::SPA_PROP_softVolumes, floats(vec![1.; 65])),
            Property::new(sys::SPA_PROP_channelVolumes, floats(vec![1.])),
            params(vec![
                key("channelmix.max-volume"),
                Value::Float(0.5),
                key("channelmix.max-volume"),
                Value::Float(1.),
                key("channelmix.min-volume"),
                Value::Float(0.125),
                key("channelmix.lock-volumes"),
            ]),
        ]);
        assert_eq!(
            measurement(Pod::from_bytes(&bytes).unwrap()),
            Levels {
                gain: Some(0.25),
                channels: Some(vec![1.]),
                floor: Some(0.125),
                invalid: true,
                ..Default::default()
            }
        );
        let bytes = encode(vec![params(vec![
            key("channelmix.min-volume"),
            Value::Float(f32::NAN),
            key("channelmix.max-volume"),
            Value::String("10".into()),
            key("channelmix.lock-volumes"),
            Value::Bool(true),
        ])]);
        assert_eq!(
            measurement(Pod::from_bytes(&bytes).unwrap()).validated(),
            Levels {
                locked: Some(true),
                invalid: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn oversized_or_repeated_params_cannot_supply_a_partial_limit() {
        let mut many = vec![key("channelmix.max-volume"), Value::Float(1.)];
        for _ in 0..MAX_PAIRS {
            many.extend([key("other"), Value::Bool(true)]);
        }
        for mut properties in [
            vec![params(many)],
            vec![
                params(vec![key("channelmix.max-volume"), Value::Float(10.)]),
                params(vec![]),
            ],
            vec![params(vec![
                key("ignored"),
                key(&"x".repeat(MAX_PARAMS_BYTES as usize)),
            ])],
            vec![Property::new(sys::SPA_PROP_params, Value::Float(1.))],
        ] {
            properties.push(Property::new(sys::SPA_PROP_volume, Value::Float(0.)));
            properties.push(Property::new(sys::SPA_PROP_softVolumes, floats(vec![])));
            let bytes = encode(properties);
            assert_eq!(
                measurement(Pod::from_bytes(&bytes).unwrap()),
                Levels {
                    gain: Some(0.),
                    invalid: true,
                    ..Default::default()
                }
            );
        }
    }

    #[test]
    fn unclassifiable_params_break_the_current_ceiling_between_valid_readings() {
        use audio_engine::{Engine, Epoch, Event, Serial, StreamId};
        let epoch = Epoch(1);
        let stream = StreamId {
            epoch,
            serial: Serial(42),
        };
        let cap = |v| params(vec![key("channelmix.max-volume"), Value::Float(v)]);
        for ambiguous in [
            encode(vec![cap(10.), cap(0.5)]),
            encode(vec![Property::new(
                sys::SPA_PROP_params,
                Value::Bool(false),
            )]),
            encode(vec![params(vec![key("channelmix.max-volume")])]),
            encode(vec![params(vec![
                key("ignored"),
                key(&"x".repeat(MAX_PARAMS_BYTES as usize)),
            ])]),
        ] {
            let mut engine = Engine::new(epoch);
            engine.apply(epoch, &Event::Added(stream)).unwrap();
            let readings: Vec<_> = [encode(vec![cap(10.)]), ambiguous, encode(vec![cap(0.5)])]
                .iter()
                .filter_map(|bytes| super::measurement(31, 32, Pod::from_bytes(bytes)))
                .map(|levels| {
                    engine.apply(epoch, &Event::Props(stream, levels)).unwrap();
                    let now = &engine
                        .opening(stream)
                        .unwrap()
                        .measurement
                        .as_ref()
                        .unwrap()
                        .levels;
                    (now.ceiling, now.invalid)
                })
                .collect();
            assert_eq!(
                readings,
                [(Some(10.), false), (None, true), (Some(0.5), false)]
            );
        }
    }

    #[test]
    fn a_hidden_suffix_cannot_disguise_a_limit_or_its_duplicate() {
        let malformed = "channelmix.max-volumeXx";
        for duplicate in [false, true] {
            let mut fields = vec![key(malformed), Value::Float(0.5)];
            if duplicate {
                fields.extend([
                    key("channelmix.max-volume"),
                    Value::Float(10.),
                    key("channelmix.lock-volumes"),
                    Value::Bool(false),
                ]);
            }
            let mut bytes = encode(vec![params(fields)]);
            let offset = bytes
                .windows(malformed.len())
                .position(|w| w == malformed.as_bytes())
                .unwrap();
            bytes[offset + "channelmix.max-volume".len()] = 0;
            assert_eq!(
                super::measurement(0, 1, Pod::from_bytes(&bytes)),
                Some(Levels {
                    invalid: true,
                    locked: duplicate.then_some(false),
                    ..Default::default()
                })
            );
        }
    }

    #[test]
    fn auxiliary_properties_alone_are_not_an_empty_mixing_reading() {
        let mixer = encode(vec![Property::new(
            sys::SPA_PROP_volume,
            Value::Float(0.25),
        )]);
        let auxiliary = encode(vec![Property::new(
            sys::SPA_PROP_monitorMute,
            Value::Bool(true),
        )]);
        let empty = encode(vec![]);
        let empty_params = encode(vec![params(vec![])]);
        assert_eq!(
            super::measurement(31, 32, Pod::from_bytes(&empty_params)),
            Some(Levels::default())
        );
        let readings: Vec<_> = [&auxiliary, &mixer, &auxiliary, &empty]
            .iter()
            .zip(31..)
            .filter_map(|(bytes, i)| super::measurement(i, i + 1, Pod::from_bytes(bytes)))
            .collect();
        assert_eq!(
            readings,
            [
                Levels {
                    gain: Some(0.25),
                    ..Default::default()
                },
                Levels::default()
            ]
        );
    }
}
