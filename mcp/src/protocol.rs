//! Validate the CLI's public wire format and disclosure scope. Validation
//! of the recording and all comparison logic stay in the CLI.
use crate::{FAILED, Result, tools::Range};
use serde::Deserialize;
use serde_json::Value;

pub const REPORT_LIMIT: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Ready { openings: Vec<Value> },
    End { reason: String },
}

const FIELDS: [&str; 5] = ["gain", "ceiling", "mute", "channels", "map"];

pub fn available(rows: &[Value]) -> bool {
    let mut last = 0;
    rows.len() <= 256
        && rows.iter().all(|row| {
            let id = row["opening"].as_u64().unwrap_or(0);
            let valid = id > last
                && id <= 512
                && size(row, 6)
                && FIELDS.iter().all(|key| row[key].is_boolean());
            last = id;
            valid
        })
}

pub fn reason_valid(reason: &str) -> bool {
    matches!(
        reason,
        "duration" | "stop" | "quota" | "limit" | "gap" | "lost" | "discovery_timeout"
    )
}

fn size(v: &Value, n: usize) -> bool {
    v.as_object().is_some_and(|obj| obj.len() == n)
}

fn reception(v: &Value) -> bool {
    matches!(v.as_u64(), Some(1..=100_000))
}

fn nullable(v: &Value, key: &str, valid: impl Fn(&Value) -> bool) -> bool {
    v.get(key)
        .is_some_and(|field| field.is_null() || valid(field))
}

fn optional(v: &Value, key: &str, required: usize) -> bool {
    match v.get(key) {
        Some(n) => size(v, required + 1) && reception(n),
        None => size(v, required),
    }
}

fn opening(v: &Value) -> bool {
    optional(v, "last_reset", 6)
        && matches!(v["opening"].as_u64(), Some(1..=512))
        && reception(&v["opened"])
        && ["first", "last", "closed"]
            .iter()
            .all(|key| nullable(v, key, reception))
        && matches!(v["count"].as_u64(), Some(0..=32_768))
}

fn comparison(v: &Value) -> bool {
    reception(&v["received"])
        && nullable(v, "before", reception)
        && ["changed", "interrupted", "resumed"].iter().all(|key| {
            v[key].as_array().is_some_and(|fields| {
                fields.len() <= 5
                    && fields
                        .iter()
                        .all(|f| f.as_str().is_some_and(|s| FIELDS.contains(&s)))
            })
        })
}

fn level(v: &Value) -> bool {
    v.as_f64().is_some_and(|x| x >= 0.)
}

fn vector(v: &Value, valid: impl Fn(&Value) -> bool) -> bool {
    v.as_array()
        .is_some_and(|a| (1..=64).contains(&a.len()) && a.iter().all(valid))
}

fn position(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.parse::<u32>().is_ok_and(|n| n.to_string() == s)
            || matches!(
                s,
                "FL" | "FR" | "FC" | "LFE" | "RL" | "RR" | "SL" | "SR" | "MONO" | "UNKNOWN"
            )
    })
}

fn detail(v: &Value, range: Range) -> bool {
    optional(v, "reset_before", 13)
        && v["opening"] == range.opening
        && comparison(v)
        && (range.from..=range.to).contains(&v["received"].as_u64().unwrap_or(0))
        && v["elapsed_ms"].is_u64()
        && v["invalid"].is_boolean()
        && nullable(v, "gain", level)
        && nullable(v, "ceiling", level)
        && nullable(v, "mute", Value::is_boolean)
        && nullable(v, "channels", |x| vector(x, level))
        && nullable(v, "map", |x| vector(x, position))
}

pub fn report(bytes: &[u8], range: Option<Range>, reason: &str) -> Result<Value> {
    if bytes.len() > REPORT_LIMIT {
        return Err("report_too_large");
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| FAILED)?;
    let end = &v["end"];
    let rows = v["openings"].as_array().ok_or(FAILED)?;
    if v["version"] != 1
        || v["epoch"] != 1
        || !nullable(&v, "ready", reception)
        || !size(end, 5)
        || end["reason"] != reason
        || end["tail_uncertain"] != true
        || !end["elapsed_ms"].is_u64()
        || !nullable(end, "last_received", reception)
        || !nullable(end, "break_received", reception)
        || matches!(reason, "gap" | "lost") != reception(&end["break_received"])
        || rows.len() > 512
        || !rows.iter().all(opening)
    {
        return Err(FAILED);
    }
    let valid = match range {
        None => {
            size(&v, 7)
                && v["omitted"].is_u64()
                && v["changes"].as_array().is_some_and(|changes| {
                    changes.len() <= 128
                        && changes.iter().all(|c| {
                            size(c, 6)
                                && comparison(c)
                                && rows.iter().any(|row| row["opening"] == c["opening"])
                        })
                })
        }
        Some(range) => {
            size(&v, 6)
                && rows.len() == 1
                && rows[0]["opening"] == range.opening
                && v["readings"]
                    .as_array()
                    .is_some_and(|a| a.iter().all(|row| detail(row, range)))
        }
    };
    valid.then_some(v).ok_or(FAILED)
}
