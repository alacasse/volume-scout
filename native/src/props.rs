use pipewire::spa::{
    pod::{Pod, Value, ValueArray, deserialize::PodDeserializer},
    sys,
    utils::{Id, SpaTypes},
};
use volume_scout_observer::Levels;

fn decode(pod: &Pod) -> Levels {
    let Ok(object) = pod.as_object() else {
        return Levels::default();
    };
    if object.type_() != SpaTypes::ObjectParamProps {
        return Levels::default();
    }
    let value = |key| Some(object.find_prop(Id(key))?.value());
    let array = |key| {
        let pod = value(key)?;
        if !pod.is_array()
            || !(8..=8 + 64 * 4).contains(&pod.size())
            || !pod.size().is_multiple_of(4)
        {
            return None;
        }
        // as_bytes omits SPA's trailing alignment. The deserializer consumes
        // that padding even for a single channel. Never read past the pod.
        let bytes = pod.as_bytes();
        let mut aligned = [0; 16 + 64 * 4];
        aligned[..bytes.len()].copy_from_slice(bytes);
        let (_, Value::ValueArray(array)) =
            PodDeserializer::deserialize_any_from(&aligned[..bytes.len().next_multiple_of(8)])
                .ok()?
        else {
            return None;
        };
        Some(array)
    };
    let map = match array(sys::SPA_PROP_channelMap) {
        Some(ValueArray::Id(v)) => Some(v.into_iter().map(|id| id.0.to_string()).collect()),
        _ => None,
    };
    let invalid_map = value(sys::SPA_PROP_channelMap).is_some() && map.is_none();
    Levels {
        gain: value(sys::SPA_PROP_volume)
            .and_then(|p| p.get_float().ok())
            .map(f64::from),
        mute: value(sys::SPA_PROP_mute).and_then(|p| p.get_bool().ok()),
        channels: match array(sys::SPA_PROP_channelVolumes) {
            Some(ValueArray::Float(v)) if !invalid_map => {
                Some(v.into_iter().map(f64::from).collect())
            }
            _ => None,
        },
        map,
        invalid: invalid_map,
    }
}

pub(super) fn measurement(pod: &Pod) -> Levels {
    let mut levels = decode(pod);
    // An empty SPA channel map supplies no positions. The observer validates
    // channel count only against supplied positions.
    levels.map = levels.map.filter(|m| !m.is_empty());
    levels
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipewire::spa::pod::{Object, Property, serialize::PodSerializer};
    use std::io::Cursor;
    use volume_scout_core::PlaybackId;
    use volume_scout_observer::PlaybackObservation;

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
            let playback = PlaybackObservation::new(PlaybackId(1), None, &levels).playback;
            assert_eq!(playback.gain, Some(0.25));
            assert_eq!(playback.mute, Some(true));
            assert_eq!(playback.channels, None);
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
            assert_eq!(
                decode(pod).map.as_ref().map(Vec::len),
                map.as_ref().map(Vec::len)
            );
            let levels = measurement(pod);
            let playback = PlaybackObservation::new(PlaybackId(1), None, &levels).playback;
            assert_eq!(playback.gain, None);
            assert_eq!(playback.mute, Some(true));
            assert_eq!(playback.channels, Some(vec![0.5, 0.125]));
        }
    }
}
