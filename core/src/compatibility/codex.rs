//! The application name is shared with other Chromium clients. Only the
//! complete signature supports both binary spellings. Keep the historical
//! visibility key even when the incoming ID is different. The key alone
//! cannot identify a sender.

use super::Signature;

const PROFILE: &str = "local.codex.playback";

pub(super) const SIGNATURE: Signature = Signature {
    id: "codex",
    name: "Chromium",
    binary: "ChatGPT",
    alias: "ChatGPT (deleted)",
    prefer_signature: true,
    insufficient_id: Some(PROFILE),
    visibility_id: Some(PROFILE),
};
