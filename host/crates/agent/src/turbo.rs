//! Antigravity's Turbo: the official `agy acp --dangerously-skip-permissions` launch flag, not an ACP mode the session
//! can switch to. A bot keeps it under the cross-agent id for a mode that never asks ([`BYPASS`], Claude's id for its
//! own `--dangerously-skip-permissions`); "Turbo" is only the name clients show for it on Antigravity.

use crate::modes::BYPASS;
use serde_json::{Value, json};

/// The agent whose official CLI has the flag.
pub const BACKEND: &str = "antigravity";

/// The CLI flag that makes official `agy acp` run every command without asking.
pub const SKIP_PERMISSIONS: &str = "--dangerously-skip-permissions";

/// Its name in the clients.
// interface-text-ok: one of the agent's own modes, which every app shows as the agent lists them
pub const NAME: &str = "Turbo";

/// What clients see for Turbo, when the agent doesn't already list a mode by its id.
// interface-text-ok: one of the agent's own modes, which every app shows as the agent lists them
pub fn mode() -> Value {
    json!({
        "id": BYPASS,
        "name": NAME,
        "description": "Runs every command without asking (agy's --dangerously-skip-permissions).",
    })
}

/// Appends Turbo to a mode catalog once, by id (never by name), leaving an agent's own entry untouched.
pub fn append_to(catalog: &mut Value) {
    let Some(modes) = catalog["modes"].as_array_mut().filter(|modes| !modes.is_empty()) else { return };
    if modes.iter().all(|m| m["id"] != BYPASS) {
        modes.push(mode());
    }
}

/// Whether a bot of agent `backend` in `mode` wants Turbo: Antigravity in the mode that never asks.
pub fn is_mode(backend: &str, mode: Option<&str>) -> bool {
    // Only native, unrestricted ids carry across to this launch flag. Codync's approveAll
    // answers the agent's requests but must not change its sandbox or launch arguments.
    backend == BACKEND && matches!(mode, Some(BYPASS | "agent-full-access" | "fullAccess" | "yolo" | "bypass"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turbo_is_appended_once_and_only_by_id() {
        let mut catalog = json!({"modes": [
            {"id": "default", "name": "Default"},
            {"id": BYPASS, "name": "Different words"},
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

    #[test]
    fn only_antigravity_in_the_mode_that_never_asks_is_turbo() {
        assert!(is_mode("antigravity", Some(BYPASS)));
        assert!(!is_mode("claude", Some(BYPASS)), "Claude's own bypass mode is its ACP mode, not a launch flag");
        assert!(!is_mode("antigravity", Some("auto")));
        assert!(!is_mode("antigravity", None));
    }
}
