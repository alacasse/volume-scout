use crate::{Result, UNKNOWN};
use rmcp::model::{JsonObject, Tool};
use serde_json::{Value, json};

const INVALID: &str = "invalid_arguments";
const MIN_BYTES: u64 = 1024;
const MAX_BYTES: u64 = 8 << 20;
const DEFAULT_BYTES: u64 = 4 << 20;
const MAX_SECONDS: u64 = 300;

pub fn list() -> Vec<Tool> {
    let id = json!({"type":"string","pattern":"^[0-9a-f]{32}$"});
    let number = json!({"type":"integer","minimum":1});
    let tool = |name: &'static str,
                description: &'static str,
                properties: Value,
                required: &str| {
        let schema = json!({"type":"object","properties":properties,"required":[required],"additionalProperties":false});
        Tool::new(name, description, schema.as_object().unwrap().clone())
    };
    vec![
        tool(
            "start_capture",
            "With consent, observe all visible playbacks. Shares availability. Kept locally up to ten minutes after end. Wait for ready before asking for reproduction.",
            json!({"duration_s":{"type":"integer","minimum":1,"maximum":MAX_SECONDS},
                "max_bytes":{"type":"integer","minimum":MIN_BYTES,"maximum":MAX_BYTES,"default":DEFAULT_BYTES}}),
            "duration_s",
        ),
        tool(
            "finish_capture",
            "Stop observation and confirm the actual end. Returns no measurements.",
            json!({"capture_id":id}),
            "capture_id",
        ),
        tool(
            "read_capture",
            "Share only authorized evidence after finish. Omit all selectors for global summary or supply opening, from and to together for direct inclusive detail (including end and predecessor references).",
            json!({"capture_id":id,"opening":number,"from":number,"to":number}),
            "capture_id",
        ),
        tool(
            "discard_capture",
            "Stop if active and delete this private capture.",
            json!({"capture_id":id}),
            "capture_id",
        ),
    ]
}

#[derive(Debug, Clone, Copy)]
pub struct Range {
    pub opening: u64,
    pub from: u64,
    pub to: u64,
}

#[derive(Debug)]
pub enum Operation {
    Start { seconds: u64, bytes: u64 },
    Finish(String),
    Read(String, Option<Range>),
    Discard(String),
}

pub fn parse(name: &str, mut args: JsonObject) -> Result<Operation> {
    use Operation::*;
    let positive = |v: &Value| v.as_u64().filter(|&n| n > 0).ok_or(INVALID);
    if name == "start_capture" {
        let seconds = positive(&args.remove("duration_s").ok_or(INVALID)?)?;
        let bytes = args
            .remove("max_bytes")
            .as_ref()
            .map(positive)
            .transpose()?
            .unwrap_or(DEFAULT_BYTES);
        if args.is_empty() && seconds <= MAX_SECONDS && (MIN_BYTES..=MAX_BYTES).contains(&bytes) {
            return Ok(Start { seconds, bytes });
        }
        return Err(INVALID);
    }
    let Some(Value::String(id)) = args.remove("capture_id") else {
        return Err(INVALID);
    };
    if id.len() != 32
        || !id
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(UNKNOWN);
    }
    match name {
        "finish_capture" if args.is_empty() => Ok(Finish(id)),
        "discard_capture" if args.is_empty() => Ok(Discard(id)),
        "read_capture" if args.is_empty() => Ok(Read(id, None)),
        "read_capture" if args.len() == 3 => {
            let get = |key: &str| positive(args.get(key).ok_or(INVALID)?);
            let range = Range {
                opening: get("opening")?,
                from: get("from")?,
                to: get("to")?,
            };
            if range.from > range.to {
                return Err(INVALID);
            }
            Ok(Read(id, Some(range)))
        }
        _ => Err(INVALID),
    }
}
