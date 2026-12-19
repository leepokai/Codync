//! Each agent's own idle compaction: summarizing a session on its own while it waits, before the prompt cache
//! expires. Which agents have one, whether it runs in the mode an app drives the agent in (ACP, or Claude Code's
//! stream-json), and what the user set in the agent's own config, which an app leaves as it is. An app that compacts
//! idle sessions itself does so only where the agent's own doesn't run, so no session is compacted twice.
//!
//! - Claude Code: `idleCompaction` (default `true`) in any settings file; it runs in the interactive terminal, VS Code
//!   and the desktop app only, not in `-p` or the Agent SDK. An app turns it off per process through its session
//!   settings ([`claude_settings_off`]), which also stops its summary on resume.
//!   <https://code.claude.com/docs/en/settings-reference#idlecompaction>
//! - oh-my-pi: `compaction.idleEnabled` (default `true`); its SDK, RPC and ACP sessions never run idle work unless the
//!   embedder asks (`enableIdleMaintenance`). <https://github.com/can1357/oh-my-pi/blob/main/docs/compaction.md>
//! - Hermes Agent: its cache-edge compaction runs only where the TUI or a messaging gateway polls it, never in its ACP
//!   adapter; `compression.idle_compact_after_seconds` (default off) compacts on the next message in ACP, not while
//!   idle. <https://github.com/NousResearch/hermes-agent/tree/main/agent/prompt_cache_lifecycle>
//! - OpenCode: the experimental `idle_compaction` flag (default off, `experimental.idle_compaction`), in its core
//!   session, so in ACP too (unverified by a run).

use crate::project_mcp::ClaudeHome;
use crate::user_config::{json_file, var, yaml_file};
use serde_json::Value;
use std::path::Path;

/// Where an agent's own idle compaction runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    /// In the mode an app drives it in: where it's on, the app's own must not run.
    Runs,
    /// Only in the agent's own app: an app driving it compacts idle sessions itself.
    Interactive,
}

/// Agent `id`'s own idle compaction, where it has one.
pub fn native(id: &str) -> Option<Native> {
    match id {
        "claude" | "omp" | "hermes" => Some(Native::Interactive),
        "opencode" => Some(Native::Runs),
        _ => None,
    }
}

/// Blocking: whether the user's own config turns agent `id`'s idle compaction on or off, for a process started with
/// `env` in `cwd` (Claude Code's from `claude`, its login's home); none where it doesn't say.
pub fn users_own(id: &str, env: &[(String, String)], cwd: &Path, claude: Option<&ClaudeHome>) -> Option<bool> {
    match id {
        "claude" => {
            // The closest file first: local, then the project's, then the user's.
            let project = [".claude/settings.local.json", ".claude/settings.json"].map(|f| cwd.join(f));
            let files = project.into_iter().chain(claude.map(ClaudeHome::settings));
            files.filter_map(|f| json_file(&f)).find_map(|s| s["idleCompaction"].as_bool())
        }
        "omp" => {
            let global = var(env, "PI_CODING_AGENT_DIR").or_else(|| Some(dirs::home_dir()?.join(".omp").join("agent")));
            let files = [cwd.join(".omp").join("config.yml")].into_iter().chain(global.map(|d| d.join("config.yml")));
            files.filter_map(|f| yaml_file(&f)).find_map(|c| c["compaction"]["idleEnabled"].as_bool())
        }
        "opencode" => {
            if let Some(flags) = var(env, "OPENCODE_FLAGS") {
                let flags = flags.to_string_lossy().into_owned();
                if flags.split(',').any(|f| f.trim() == "idle_compaction") {
                    return Some(true);
                }
            }
            let user = var(env, "XDG_CONFIG_HOME").or_else(|| Some(dirs::home_dir()?.join(".config")));
            let files = ["opencode.jsonc", "opencode.json", ".opencode/opencode.jsonc", ".opencode/opencode.json"]
                .map(|f| cwd.join(f))
                .into_iter()
                .chain(
                    user.into_iter()
                        .flat_map(|d| [d.join("opencode/opencode.jsonc"), d.join("opencode/opencode.json")]),
                );
            files.filter_map(|f| json_file(&f)).find_map(|c| c["experimental"]["idle_compaction"].as_bool())
        }
        _ => None,
    }
}

/// Whether the agent's own idle compaction does the work for a session whose user wants it `on`, and the app's own
/// must stay off: only where it runs in the app's mode and the user turned it on in the agent's own config (`own`).
pub fn agents_own_runs(id: &str, own: Option<bool>) -> bool {
    native(id) == Some(Native::Runs) && own == Some(true)
}

/// Turns Claude Code's own idle compaction off in a session's `settings` (an app's settings source, above the
/// user's and the project's): only where the user's own config doesn't set it.
pub fn claude_settings_off(settings: &mut Value) {
    settings["idleCompaction"] = false.into();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-agent-idle-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn only_opencodes_runs_where_an_app_drives_it() {
        assert_eq!(native("claude"), Some(Native::Interactive));
        assert_eq!(native("opencode"), Some(Native::Runs));
        assert_eq!(native("codex"), None);
        assert!(agents_own_runs("opencode", Some(true)));
        assert!(!agents_own_runs("opencode", None), "off by default");
        assert!(!agents_own_runs("claude", Some(true)), "not in stream-json: the app's own does it");
    }

    #[test]
    fn claude_codes_closest_settings_file_wins() {
        let dir = scratch();
        let home = ClaudeHome::ConfigDir(dir.join("home"));
        std::fs::create_dir_all(dir.join("home")).expect("dir");
        std::fs::create_dir_all(dir.join("work/.claude")).expect("dir");
        let cwd = dir.join("work");
        assert_eq!(users_own("claude", &[], &cwd, Some(&home)), None);
        std::fs::write(dir.join("home/settings.json"), r#"{"idleCompaction": false}"#).expect("write");
        assert_eq!(users_own("claude", &[], &cwd, Some(&home)), Some(false));
        std::fs::write(cwd.join(".claude/settings.local.json"), r#"{"idleCompaction": true}"#).expect("write");
        assert_eq!(users_own("claude", &[], &cwd, Some(&home)), Some(true));
        let mut settings = json!({"permissions": {}});
        claude_settings_off(&mut settings);
        assert_eq!(settings["idleCompaction"], json!(false));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn opencode_and_oh_my_pi_read_their_own_files() {
        let dir = scratch();
        let none = dir.join("none").to_string_lossy().into_owned();
        let env = vec![("XDG_CONFIG_HOME".to_owned(), none.clone()), ("PI_CODING_AGENT_DIR".to_owned(), none)];
        assert_eq!(users_own("opencode", &env, &dir, None), None);
        std::fs::write(dir.join("opencode.json"), r#"{"experimental": {"idle_compaction": true}}"#).expect("write");
        assert_eq!(users_own("opencode", &env, &dir, None), Some(true));
        let flagged = [("OPENCODE_FLAGS".to_owned(), "a,idle_compaction".to_owned())];
        assert_eq!(users_own("opencode", &flagged, &dir.join("none"), None), Some(true));
        std::fs::create_dir_all(dir.join(".omp")).expect("dir");
        std::fs::write(dir.join(".omp/config.yml"), "compaction:\n  idleEnabled: false\n").expect("write");
        assert_eq!(users_own("omp", &env, &dir, None), Some(false));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
