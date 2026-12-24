//! The optional tool-call budget Codync passes to its native Codex adapter.

use serde_json::Value;

/// Private ACP `McpServer._meta` key; the host attaches it only for native Codex.
pub const META_KEY: &str = "dev.codync/toolTimeoutSec";
pub const MAX_SECONDS: u64 = 86_400;

/// Validates the budget where it crosses a JSON boundary. It is a whole number of seconds.
pub fn seconds(value: &Value) -> Option<u64> {
    value.as_u64().filter(|s| (1..=MAX_SECONDS).contains(s))
}
