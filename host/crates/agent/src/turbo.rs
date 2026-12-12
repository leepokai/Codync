//! Antigravity's Turbo permission level: a launch-time flag, not an ACP mode the session can switch to.

use serde_json::{Value, json};

/// The mode id kept in `BotConfig::mode` and offered to clients.
pub const TURBO: &str = "turbo";

/// The CLI flag that makes official `agy acp` run every command without asking.
pub const SKIP_PERMISSIONS: &str = "--dangerously-skip-permissions";

/// What clients see for Turbo, when the agent doesn't already list it.
pub fn mode() -> Value {
    json!({
        "id": TURBO,
        "name": "Turbo",
        "description": "Run all commands without restrictions (--dangerously-skip-permissions).",
    })
}

/// Appends Turbo to a mode catalog once, by id (never by name), leaving an agent's own entry untouched.
pub fn append_to(catalog: &mut Value) {
    if catalog["modes"].as_array().is_none_or(Vec::is_empty) {
        return;
    }
    let Some(modes) = catalog["modes"].as_array_mut() else { return };
    if modes.iter().any(|m| m["id"] == TURBO) {
        return;
    }
    modes.push(mode());
}

/// Whether a bot mode is Turbo.
pub fn is_mode(mode: Option<&str>) -> bool {
    mode == Some(TURBO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turbo_is_appended_once_and_only_by_id() {
        let mut catalog = json!({"modes": [
            {"id": "default", "name": "Default"},
            {"id": TURBO, "name": "Different words"},
        ]});
        append_to(&mut catalog);
        assert_eq!(catalog["modes"].as_array().unwrap().len(), 2);
        assert_eq!(catalog["modes"][1]["name"], "Different words");

        let mut catalog = json!({"modes": [{"id": "default", "name": "Default"}]});
        append_to(&mut catalog);
        assert_eq!(catalog["modes"][1], mode());
        append_to(&mut catalog);
        assert_eq!(catalog["modes"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn an_empty_catalog_is_left_alone() {
        let mut catalog = json!({"modes": []});
        append_to(&mut catalog);
        assert_eq!(catalog["modes"], json!([]));
    }
}
