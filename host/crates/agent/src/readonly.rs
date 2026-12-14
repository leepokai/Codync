//! How each agent can be kept from changing anything while it only reads and plans: an app that runs an agent
//! "read only" (Codync's plan threads) asks [`hold`] which layer holds it, and runs it where that layer is enough.
//!
//! The layers, strongest first:
//! - [`Hold::Mode`]: the agent has a read-only mode of its own (Claude Code's `plan` with [`claude_settings`],
//!   Codex's `read-only` with its OS sandbox, Copilot's `plan`), which blocks writes and asks before anything
//!   unclear, so the app's answer to each request holds the rest.
//! - [`Hold::Gate`]: no read-only mode that holds, but in its asking mode (with [`opencode_config`] for OpenCode) it
//!   asks before every write and every shell command (checked against the real agent), so the app's answer to each
//!   request holds it all the same.
//! - [`Hold::Copy`]: nothing checked holds it: it may write without asking. It works on a throwaway copy of the
//!   folder, whose changes are thrown away, and the app still refuses whatever it does ask.
//!
//! An agent no check has placed is [`Hold::Copy`]: unknown is treated as unsafe. Above all of them, [`Hold::Sandbox`]:
//! an app that runs the agent in an OS sandbox (Codync's `codync-sandbox`) needs none of these layers.

use serde::Serialize;

/// What keeps an agent from changing the user's files while it plans (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    /// Its own read-only mode, with every request answered by the app.
    Mode,
    /// Its asking mode, which asks before every write and command; every request answered by the app.
    Gate,
    /// A throwaway copy of the folder: it may write without asking.
    Copy,
    /// An OS sandbox the app runs it in, which refuses every write to the user's files: it keeps its usual mode and
    /// permission requests. [`hold`] never says so; the app does, where it has one.
    Sandbox,
}

/// Which layer holds agent `backend` (a backend id) read only, as checked against each agent
/// (docs/upstream-agents, "Read only" rows).
pub fn hold(backend: &str) -> Hold {
    match backend {
        // Codex: its `read-only` sandbox refused writes at the OS level under `codex sandbox`; a turn over ACP wasn't
        // run (no login on the checking computer).
        "claude" | "codex" | "copilot" => Hold::Mode,
        // OpenCode's `plan` mode runs shell commands, `touch` included, without asking: only its config makes it ask.
        "opencode" | "antigravity" => Hold::Gate,
        _ => Hold::Copy,
    }
}

/// Claude Code's session settings for a read-only session: no file-writing tools at all, and every shell command
/// asked about (Claude runs commands it judges read-only, and any an allow rule covers, without asking; an `ask` rule
/// outranks an `allow`). Added to `settings` (`_meta.claudeCode.options.settings`).
pub fn claude_settings(settings: &mut serde_json::Value) {
    let permissions = &mut settings["permissions"];
    permissions["deny"] = serde_json::json!(["Edit", "Write", "MultiEdit", "NotebookEdit"]);
    permissions["ask"] = serde_json::json!(["Bash"]);
}

/// The environment variable Codync's Codex adapter reads its config from (a JSON object).
pub const CODEX_CONFIG: &str = "CODEX_CONFIG";

/// The environment variable OpenCode reads extra config from (a JSON object).
pub const OPENCODE_CONFIG: &str = "OPENCODE_CONFIG_CONTENT";

/// Codex's config ([`CODEX_CONFIG`]) for a read-only session: its OS sandbox refuses every write.
pub fn codex_config(config: &mut serde_json::Value) {
    config["sandbox_mode"] = "read-only".into();
}

/// OpenCode's config ([`OPENCODE_CONFIG`]) for a read-only session: edits refused, every shell command and web
/// fetch asked about.
pub fn opencode_config() -> serde_json::Value {
    serde_json::json!({"permission": {"edit": "deny", "bash": "ask", "webfetch": "ask"}})
}

/// Sets in `env`, the launch environment of agent `backend`, what holds it read only from launch: Codex's read-only
/// sandbox (over the config already there, kept otherwise) and OpenCode's asking config. Other agents get nothing.
pub fn launch_env(backend: &str, env: &mut Vec<(String, String)>) {
    let (key, config) = match backend {
        "codex" => {
            let saved = env.iter().find(|(k, _)| k == CODEX_CONFIG).and_then(|(_, v)| serde_json::from_str(v).ok());
            let mut config = saved.filter(serde_json::Value::is_object).unwrap_or_else(|| serde_json::json!({}));
            codex_config(&mut config);
            (CODEX_CONFIG, config)
        }
        "opencode" => (OPENCODE_CONFIG, opencode_config()),
        _ => return,
    };
    env.retain(|(k, _)| k != key);
    env.push((key.into(), config.to_string()));
}

impl Hold {
    /// Whether the agent works in the user's own folder (its requests answered by the app), not a copy.
    pub fn in_place(self) -> bool {
        self != Self::Copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_no_check_has_placed_works_on_a_copy() {
        assert_eq!(hold("claude"), Hold::Mode);
        assert_eq!(hold("opencode"), Hold::Gate, "its plan mode runs commands without asking");
        assert_eq!(hold("gemini"), Hold::Copy, "not checked yet");
        assert_eq!(hold("some-new-agent"), Hold::Copy);
        assert!(!hold("goose").in_place());
    }

    #[test]
    fn codex_gets_a_read_only_sandbox_over_its_saved_config_and_opencode_asks() {
        let mut env = vec![(CODEX_CONFIG.to_owned(), serde_json::json!({"model_provider": "mine"}).to_string())];
        launch_env("codex", &mut env);
        assert_eq!(env.len(), 1);
        let config: serde_json::Value = serde_json::from_str(&env[0].1).expect("json");
        assert_eq!(config, serde_json::json!({"model_provider": "mine", "sandbox_mode": "read-only"}));
        let mut env = Vec::new();
        launch_env("opencode", &mut env);
        assert_eq!(env, [(OPENCODE_CONFIG.to_owned(), opencode_config().to_string())]);
        let mut env = Vec::new();
        launch_env("gemini", &mut env);
        assert!(env.is_empty(), "nothing at launch holds it");
    }
}
