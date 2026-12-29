//! Validate the entire file before emitting any evidence. Filtering happens
//! after comparison so the first selected row keeps its real predecessor.
use crate::{Result, Selection, format::*};
use audio_engine::Epoch;
use rustix::fs::OFlags;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufWriter, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use volume_scout_core::PlaybackId;
use volume_scout_observer::{Comparison, FieldChange, ReadingSeries};

const INVALID: &str = "invalid, unsupported or incomplete capture";
const SUMMARY_LIMIT: usize = 128;

#[derive(Serialize, Default)]
struct Opening {
    opening: u64,
    opened: u64,
    closed: Option<u64>,
    first: Option<u64>,
    last: Option<u64>,
    count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_reset: Option<u64>,
    #[serde(skip)]
    series: ReadingSeries,
}

#[derive(Serialize)]
struct Change {
    opening: u64,
    before: Option<u64>,
    received: u64,
    changed: Vec<&'static str>,
    interrupted: Vec<&'static str>,
    resumed: Vec<&'static str>,
}

impl Change {
    fn new(c: Comparison) -> Self {
        let fields = [
            ("gain", c.gain),
            ("ceiling", c.ceiling),
            ("mute", c.mute),
            ("channels", c.channels),
            ("map", c.map),
        ];
        let names = |kind| {
            fields
                .iter()
                .filter_map(|&(name, state)| (kind == state).then_some(name))
                .collect()
        };
        Self {
            opening: c.after.opening.0,
            before: c.before.map(|r| r.received),
            received: c.after.received,
            changed: names(FieldChange::Changed),
            interrupted: names(FieldChange::Interrupted),
            resumed: names(FieldChange::Resumed),
        }
    }
}

#[derive(Serialize)]
struct Detail {
    #[serde(flatten)]
    comparison: Change,
    #[serde(skip_serializing_if = "Option::is_none")]
    reset_before: Option<u64>,
    elapsed_ms: u64,
    #[serde(flatten)]
    values: Values,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Evidence {
    Summary {
        changes: Vec<Change>,
        omitted: usize,
    },
    Detail {
        readings: Vec<Detail>,
    },
}

#[derive(Serialize)]
struct Report {
    version: u8,
    epoch: u64,
    ready: Option<u64>,
    openings: Vec<Opening>,
    #[serde(flatten)]
    evidence: Evidence,
    end: End,
}

fn decode<T: DeserializeOwned + Serialize>(bytes: &[u8]) -> Result<T> {
    if bytes.len() > MAX_LINE {
        return Err(INVALID);
    }
    let value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    // Version 1 requires all optional fields (explicit null), no extensions,
    // canonical numbers, and a final newline even on the footer.
    if line(&value) != bytes {
        return Err(INVALID);
    }
    Ok(value)
}

fn report(bytes: &[u8], selection: Selection) -> Result<Report> {
    let body = bytes.strip_prefix(HEADER).ok_or(INVALID)?;
    let mut lines = body.split_inclusive(|b| *b == b'\n');
    let footer: Footer = decode(lines.next_back().ok_or(INVALID)?)?;
    let end = footer.end;
    if !end.tail_uncertain || footer.records > MAX_RECORDS || end.elapsed_ms > 303_000 {
        return Err(INVALID);
    }
    let mut evidence = if selection.opening.is_some() {
        Evidence::Detail {
            readings: Vec::new(),
        }
    } else {
        Evidence::Summary {
            changes: Vec::new(),
            omitted: 0,
        }
    };
    let mut openings = BTreeMap::<u64, Opening>::new();
    let mut active = 0;
    let mut ready = None;
    let mut last = None;
    let mut received = 0;
    let mut elapsed = 0;
    let mut count = 0;
    for bytes in lines {
        let r: Record = decode(bytes)?;
        count += 1;
        if count > footer.records
            || r.received <= received
            || r.received >= MAX_TRANSITIONS
            || r.elapsed_ms < elapsed
            || r.elapsed_ms > end.elapsed_ms
        {
            return Err(INVALID);
        }
        received = r.received;
        elapsed = r.elapsed_ms;
        match r.event {
            Event::Ready => {
                if ready.replace(received).is_some() || elapsed >= 5000 {
                    return Err(INVALID);
                }
            }
            Event::Open(id) => {
                if id == 0
                    || id > MAX_OPENINGS
                    || id > received
                    || active >= 256
                    || openings
                        .last_key_value()
                        .is_some_and(|(&prev, _)| prev >= id)
                {
                    return Err(INVALID);
                }
                openings.insert(
                    id,
                    Opening {
                        opening: id,
                        opened: received,
                        ..Opening::default()
                    },
                );
                active += 1;
            }
            Event::Reset(id) => {
                let opening = openings.get_mut(&id).ok_or(INVALID)?;
                if opening.closed.is_some() || opening.last <= opening.last_reset {
                    return Err(INVALID);
                }
                opening.last_reset = Some(received);
                opening.series = ReadingSeries::default();
            }
            Event::Close(id) => {
                let opening = openings.get_mut(&id).ok_or(INVALID)?;
                if opening.closed.replace(received).is_some() {
                    return Err(INVALID);
                }
                opening.series = ReadingSeries::default();
                active -= 1;
            }
            Event::Reading(id, values) => {
                let opening = openings.get_mut(&id).ok_or(INVALID)?;
                if opening.closed.is_some() || !values.valid() {
                    return Err(INVALID);
                }
                opening.first.get_or_insert(received);
                opening.last = Some(received);
                opening.count += 1;
                last = Some(received);
                let c = Change::new(
                    opening
                        .series
                        .observe(Epoch(1), PlaybackId(id), received, &values.levels())
                        .ok_or(INVALID)?,
                );
                match &mut evidence {
                    Evidence::Summary { changes, omitted } => {
                        if c.changed.is_empty() && c.interrupted.is_empty() && c.resumed.is_empty()
                        {
                            continue;
                        }
                        if changes.len() < SUMMARY_LIMIT {
                            changes.push(c);
                        } else {
                            *omitted += 1;
                        }
                    }
                    Evidence::Detail { readings }
                        if selection.opening == Some(id)
                            && selection
                                .range
                                .as_ref()
                                .is_none_or(|range| range.contains(&received)) =>
                    {
                        readings.push(Detail {
                            reset_before: opening.last_reset.filter(|_| c.before.is_none()),
                            comparison: c,
                            elapsed_ms: elapsed,
                            values,
                        });
                    }
                    _ => {}
                }
            }
        }
    }
    if count != footer.records
        || end.last_received != last
        || matches!(end.reason, Reason::Gap | Reason::Lost) != end.break_received.is_some()
        || end
            .break_received
            .is_some_and(|n| n <= received || n > MAX_TRANSITIONS)
        || (end.reason == Reason::DiscoveryTimeout && (ready.is_some() || end.elapsed_ms < 5000))
        || (end.reason == Reason::Duration && end.elapsed_ms < 1000)
    {
        return Err(INVALID);
    }
    if let Some(id) = selection.opening {
        if !openings.contains_key(&id) {
            return Err("unknown opening");
        }
        openings.retain(|&key, _| key == id);
    }
    Ok(Report {
        version: 1,
        epoch: 1,
        ready,
        openings: openings.into_values().collect(),
        evidence,
        end,
    })
}

pub fn run(path: &Path, selection: Selection, output: File) -> Result<()> {
    let file = File::options()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY).bits() as i32)
        .open(path)
        .map_err(|_| "cannot open capture")?;
    let metadata = file.metadata().map_err(|_| INVALID)?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err(INVALID);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read capture")?;
    if bytes.len() as u64 != metadata.len() {
        return Err(INVALID);
    }
    let report = report(&bytes, selection)?;
    let mut out = BufWriter::new(output);
    serde_json::to_writer(&mut out, &report).map_err(|_| "cannot write report")?;
    out.write_all(b"\n")
        .and_then(|_| out.flush())
        .map_err(|_| "cannot write report")
}
