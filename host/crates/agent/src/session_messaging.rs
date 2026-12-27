//! Each agent's own messaging between separate sessions of one computer (not its subagents), which an app that runs
//! its own conversations between sessions may want closed: which agents have such a channel the app can close, and
//! how, for any folder.
//!
//! - Claude Code: through its session settings ([`crate::acp::claude::refuse_peer_sessions`]).
//!   <https://code.claude.com/docs/en/cross-session-messaging#turn-off-cross-session-messaging>
//! - Qwen Code: `agents.crossSessionMessaging: false` in a system settings file of the app's, which
//!   `QWEN_CODE_SYSTEM_SETTINGS_PATH` points it at: the computer's own system settings with that one key added, so
//!   neither the project's files nor the user's are touched.
//!   <https://github.com/QwenLM/qwen-code/blob/main/docs/users/configuration/settings.md>,
//!   <https://github.com/QwenLM/qwen-code/blob/main/docs/users/features/commands.md>

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Whether agent `id` has its own channel between separate sessions of one computer that an app can close.
pub fn closable(id: &str) -> bool {
    matches!(id, "claude" | "qwen")
}

const QWEN_SYSTEM_SETTINGS: &str = "QWEN_CODE_SYSTEM_SETTINGS_PATH";

/// Blocking: closes agent `id`'s messaging between sessions for one launch through its environment `env`, with the
/// files it needs written in `dir` (a folder of the app's own): one per system settings file it starts from, so
/// launches from different ones (login profiles) never read each other's, each written whole before it replaces the
/// last. Claude Code's goes through its session settings instead, and nothing happens here.
pub fn close(id: &str, env: &mut Vec<(String, String)>, dir: &Path) -> Result<()> {
    if id != "qwen" {
        return Ok(());
    }
    let system = env
        .iter()
        .find(|(k, _)| k == QWEN_SYSTEM_SETTINGS)
        .map(|(_, v)| PathBuf::from(v))
        .or_else(|| std::env::var_os(QWEN_SYSTEM_SETTINGS).map(PathBuf::from))
        .unwrap_or_else(qwen_system_settings);
    let source = crate::registry::sha256_hex(system.to_string_lossy().as_bytes());
    let file = dir.join(format!("qwen-system-settings-{}.json", &source[..16]));
    write_qwen_settings(&system, &file)?;
    env.retain(|(k, _)| k != QWEN_SYSTEM_SETTINGS);
    env.push((QWEN_SYSTEM_SETTINGS.into(), file.to_string_lossy().into_owned()));
    Ok(())
}

/// `file`: the system settings at `system` (none: `{}`) with Qwen Code's messaging between sessions closed.
fn write_qwen_settings(system: &Path, file: &Path) -> Result<()> {
    let base: Value = match std::fs::read_to_string(system) {
        Ok(text) => serde_json::from_str(&text).with_context(|| format!("reading {}", system.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e).with_context(|| format!("reading {}", system.display())),
    };
    let mut settings = base;
    if !settings["agents"].is_object() {
        settings["agents"] = json!({});
    }
    settings["agents"]["crossSessionMessaging"] = false.into();
    let dir = file.parent().context("settings file has no folder")?;
    std::fs::create_dir_all(dir)?;
    // Written aside and renamed: a launch reading it at the same moment never sees half of it.
    let partial = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&partial, serde_json::to_string_pretty(&settings)?)
        .with_context(|| format!("writing {}", partial.display()))?;
    std::fs::rename(&partial, file).with_context(|| format!("writing {}", file.display()))
}

/// Where Qwen Code reads the computer's system settings by default.
fn qwen_system_settings() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/QwenCode/settings.json")
    } else if cfg!(windows) {
        PathBuf::from(r"C:\ProgramData\qwen-code\settings.json")
    } else {
        PathBuf::from("/etc/qwen-code/settings.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_and_qwen_code_have_a_channel_to_close_the_rest_none() {
        assert!(closable("claude") && closable("qwen"));
        for other in ["codex", "gemini", "opencode", "cursor", "copilot", "kimi", "amp", "kilo", "mistral"] {
            assert!(!closable(other), "{other}");
        }
    }

    #[test]
    fn qwen_code_gets_the_system_settings_with_its_messaging_closed() {
        let dir = std::env::temp_dir().join(format!("codync-agent-session-messaging-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let system = dir.join("system.json");
        std::fs::write(&system, r#"{"model": {"name": "qwen3"}, "agents": {"crossSessionHeldExpiry": "1m"}}"#)
            .expect("settings");
        let mut env = vec![(QWEN_SYSTEM_SETTINGS.to_owned(), system.to_string_lossy().into_owned())];
        close("qwen", &mut env, &dir).expect("closed");
        let file = PathBuf::from(&env[0].1);
        assert_eq!(env.len(), 1);
        assert_eq!(file.parent(), Some(dir.as_path()));
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("read")).expect("json");
        assert_eq!(
            written,
            json!({"model": {"name": "qwen3"}, "agents": {"crossSessionHeldExpiry": "1m", "crossSessionMessaging": false}}),
            "the computer's own system settings stay"
        );

        let missing = dir.join("none.json");
        let mut env = vec![(QWEN_SYSTEM_SETTINGS.to_owned(), missing.to_string_lossy().into_owned())];
        close("qwen", &mut env, &dir).expect("closed");
        let other = PathBuf::from(&env[0].1);
        assert_ne!(other, file, "another source settings file gets a file of its own");
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&other).expect("read")).expect("json");
        assert_eq!(written, json!({"agents": {"crossSessionMessaging": false}}), "no system settings of its own");
        let first: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("read")).expect("json");
        assert_eq!(first["model"]["name"], "qwen3", "the first launch's file keeps its own model");

        let mut env = Vec::new();
        close("claude", &mut env, &dir.join("claude")).expect("nothing");
        assert!(env.is_empty() && !dir.join("claude").exists(), "Claude Code's is in its session settings");
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
