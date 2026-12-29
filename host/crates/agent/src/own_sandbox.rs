//! Whether an agent's own sandbox is on, as the user set it up: an app that offers a sandbox around the whole agent
//! reads this first, since the two can't be combined (Seatbelt can't start inside a deny-default Seatbelt), and never
//! changes the agent's settings.
//!
//! What counts is the value a run would really get without the app's sandbox, never what the app itself passes inside
//! it ([`crate::footprint::OUTER_SANDBOX`] makes Codex run with none): the mode the user picked for the agent where
//! that decides it, else the agent's settings files. A project's own files only ever turn it off here: one that turns
//! it on doesn't replace the app's sandbox, as the project's author isn't the user.
//!
//! - Claude Code: `sandbox.enabled`, off by default; managed settings win. It sandboxes only Bash commands, on macOS,
//!   and on Linux with bubblewrap and `socat`. <https://code.claude.com/docs/en/sandboxing>
//! - Codex: its mode, else `default_permissions`, which wins over `sandbox_mode`; on when neither is set (run against
//!   codex-cli 0.167.0's `thread/start`).
//! - Antigravity: its Auto mode always; else `enableTerminalSandbox`, or `toolPermission: "proceed-in-sandbox"`. Off
//!   by default over ACP, whose sessions open in `default` (`agy` 1.5.27), and in Turbo.
//! - Gemini CLI: `GEMINI_SANDBOX`, else `tools.sandbox`, else `security.toolSandboxing`; off by default.

use crate::modes;
use crate::native::codex::config::PRESETS;
use crate::user_config::{parse_json, var};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What [`own_sandbox`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnSandbox {
    On(By),
    Off,
    /// A settings file that decides it couldn't be read, or whether it can run on this computer isn't known.
    Unknown,
}

/// What turned it on, which is where the user turns it off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The mode picked for the agent in the app (Codex's presets, Antigravity's Auto).
    Mode,
    /// The agent's own settings.
    Settings,
}

/// Whether agent `backend` has a sandbox of its own that this module can read.
pub fn has_own_sandbox(backend: &str) -> bool {
    matches!(backend, "claude" | "codex" | "antigravity" | "gemini")
}

/// Blocking: whether the own sandbox of agent `backend` holds a run in `cwd` started with launch environment `env`,
/// by a bot set to `mode` (the app's setting, not one lowered for a turn). [`OwnSandbox::Off`] for an agent without
/// one.
pub fn own_sandbox(backend: &str, mode: Option<&str>, env: &[(String, String)], cwd: &Path) -> OwnSandbox {
    let home = dirs::home_dir().unwrap_or_default();
    let found = match backend {
        "claude" => claude(env, &home, cwd),
        "codex" => codex(mode, env, &home, cwd),
        "antigravity" => antigravity(mode, env, &home),
        "gemini" => gemini(env, &home, cwd),
        _ => Ok(OwnSandbox::Off),
    };
    found.unwrap_or(OwnSandbox::Unknown)
}

/// A settings file that is there but can't be read or parsed.
struct Unread;

type Found = Result<OwnSandbox, Unread>;

fn on_or_off(on: bool) -> OwnSandbox {
    if on { OwnSandbox::On(By::Settings) } else { OwnSandbox::Off }
}

/// `path`'s text; none when there is no such file.
fn text(path: &Path) -> Result<Option<String>, Unread> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Ok(None),
        Err(_) => Err(Unread),
    }
}

/// The JSON (or JSONC) settings at `path`; null when there are none.
fn json(path: &Path) -> Result<Value, Unread> {
    match text(path)? {
        Some(text) if !text.trim().is_empty() => parse_json(&text).ok_or(Unread),
        _ => Ok(Value::Null),
    }
}

fn claude(env: &[(String, String)], home: &Path, cwd: &Path) -> Found {
    let user = var(env, "CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
    claude_in(&managed_claude(), &user, cwd, Runs::here())
}

/// Claude Code's managed settings, the one that wins first.
fn managed_claude() -> Vec<PathBuf> {
    let folder = if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode"
    } else if cfg!(windows) {
        r"C:\Program Files\ClaudeCode"
    } else {
        "/etc/claude-code"
    };
    let folder = Path::new(folder);
    let parts = std::fs::read_dir(folder.join("managed-settings.d")).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> =
        parts.map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "json")).collect();
    // A later drop-in wins over an earlier one, and any over the main file.
    files.sort_by(|a, b| b.cmp(a));
    files.push(folder.join("managed-settings.json"));
    files
}

/// Whether Claude Code's command sandbox can run on this computer.
#[derive(Clone, Copy)]
enum Runs {
    Yes,
    No,
    Unsure,
}

impl Runs {
    fn here() -> Self {
        if cfg!(target_os = "macos") {
            Self::Yes
        } else if cfg!(target_os = "linux") {
            match ["bwrap", "socat"].iter().all(|tool| crate::backends::which(tool).is_some()) {
                true if userns_restricted() => Self::Unsure,
                true => Self::Yes,
                false => Self::No,
            }
        } else {
            Self::No
        }
    }
}

/// Linux: whether `AppArmor` refuses unprivileged user namespaces (Ubuntu 24.04's default), so an agent's bubblewrap or
/// namespaces run only with a profile that lets that program make them.
fn userns_restricted() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/apparmor_restrict_unprivileged_userns")
        .is_ok_and(|value| value.trim() != "0")
}

fn claude_in(managed: &[PathBuf], user: &Path, cwd: &Path, runs: Runs) -> Found {
    let enabled = |path: &Path| json(path).map(|settings| settings["sandbox"]["enabled"].as_bool());
    let mut set = None;
    for file in managed {
        set = set.or(enabled(file)?);
    }
    if set.is_none() {
        let user = user.join("settings.json");
        set = enabled(&user)?;
        if set == Some(true) {
            for file in [".claude/settings.local.json", ".claude/settings.json"].map(|f| cwd.join(f)) {
                if file != user && enabled(&file)? == Some(false) {
                    return Ok(OwnSandbox::Off);
                }
            }
        }
    }
    Ok(match (set, runs) {
        (Some(true), Runs::Yes) => OwnSandbox::On(By::Settings),
        (Some(true), Runs::Unsure) => OwnSandbox::Unknown,
        _ => OwnSandbox::Off,
    })
}

fn codex(mode: Option<&str>, env: &[(String, String)], home: &Path, cwd: &Path) -> Found {
    if let Some(sandbox) = codex_mode(mode) {
        return Ok(if sandbox == FULL_ACCESS { OwnSandbox::Off } else { OwnSandbox::On(By::Mode) });
    }
    let user = var(env, "CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    codex_in(Path::new("/etc/codex"), &user, cwd)
}

/// Codex's sandbox with no limits.
const FULL_ACCESS: &str = "danger-full-access";

/// The sandbox Codex runs with in `mode`, where that names one of its presets; none for a mode that leaves the thread
/// as Codex's own config opens it.
fn codex_mode(mode: Option<&str>) -> Option<&'static str> {
    let listed: Vec<Value> = PRESETS.iter().map(|p| serde_json::json!({"id": p.id, "name": p.name})).collect();
    let session = serde_json::json!({"modes": {"availableModes": listed}});
    let modes = modes::Modes::from_session(&session, "codex")?;
    let id = match modes::switch(Some(&modes), mode) {
        modes::Switch::To(mode) | modes::Switch::StandIn(mode) => mode.id.clone(),
        modes::Switch::Stay | modes::Switch::Missing => return None,
    };
    PRESETS.iter().find(|p| p.id == id).map(|p| p.sandbox)
}

fn codex_in(system: &Path, user: &Path, cwd: &Path) -> Found {
    let sandboxed = |path: &Path| text(path)?.map_or(Ok(None), |text| codex_sandboxed(&text));
    if let Some(on) = sandboxed(&system.join("managed_config.toml"))? {
        return Ok(on_or_off(on));
    }
    let mut set = None;
    for folder in [user, system] {
        set = set.or(sandboxed(&folder.join("config.toml"))?);
    }
    let user = user.join("config.toml");
    // Codex's own default is to sandbox.
    if set.unwrap_or(true) {
        for above in cwd.ancestors() {
            let project = above.join(".codex").join("config.toml");
            if project != user && sandboxed(&project)? == Some(false) {
                return Ok(OwnSandbox::Off);
            }
        }
        // Native Windows: without `[windows] sandbox` Codex has none to run its commands in.
        if cfg!(windows) && !codex_windows(&user)? {
            return Ok(OwnSandbox::Unknown);
        }
    }
    Ok(on_or_off(set.unwrap_or(true)))
}

/// Whether the Codex config `text` sandboxes its commands; none when it doesn't say.
fn codex_sandboxed(text: &str) -> Result<Option<bool>, Unread> {
    let config: toml_edit::DocumentMut = text.parse().map_err(|_| Unread)?;
    let set = |key: &str| config.get(key).and_then(|v| v.as_str());
    // Its built-in profile for no sandbox; a profile the user wrote still runs in one.
    let profile = set("default_permissions").map(|name| name != ":danger-full-access");
    Ok(profile.or_else(|| set("sandbox_mode").map(|mode| mode != FULL_ACCESS)))
}

fn codex_windows(user: &Path) -> Result<bool, Unread> {
    let Some(text) = text(user)? else { return Ok(false) };
    let config: toml_edit::DocumentMut = text.parse().map_err(|_| Unread)?;
    Ok(config.get("windows").and_then(|w| w.get("sandbox")).is_some())
}

fn antigravity(mode: Option<&str>, env: &[(String, String)], home: &Path) -> Found {
    if crate::turbo::is_mode("antigravity", mode) {
        return Ok(OwnSandbox::Off);
    }
    // Without a recognized native Turbo id the session can still use an Auto stand-in.
    let auto = mode == Some(modes::AUTO) || (mode != Some(modes::APPROVE) && modes::asks_nothing(mode));
    let found = if auto {
        OwnSandbox::On(By::Mode)
    } else {
        let folder = var(env, "GEMINI_HOME").unwrap_or_else(|| home.join(".gemini"));
        let settings = json(&folder.join("antigravity-acp").join("settings.json"))?;
        on_or_off(
            settings["enableTerminalSandbox"] == true
                || settings["toolPermission"] == "proceed-in-sandbox"
                || settings["agentMode"] == modes::AUTO,
        )
    };
    // Where it can't start, agy drops its sandbox (an older Windows, AppArmor's restriction on Linux).
    let unsure = cfg!(windows) || (cfg!(target_os = "linux") && userns_restricted());
    Ok(if unsure && found != OwnSandbox::Off { OwnSandbox::Unknown } else { found })
}

fn gemini(env: &[(String, String)], home: &Path, cwd: &Path) -> Found {
    if let Some(set) = var(env, "GEMINI_SANDBOX") {
        let set = set.to_string_lossy().trim().to_lowercase();
        return Ok(on_or_off(!matches!(set.as_str(), "false" | "0")));
    }
    let home = var(env, "GEMINI_CLI_HOME").unwrap_or_else(|| home.to_path_buf());
    gemini_in(&home.join(".gemini").join("settings.json"), cwd)
}

fn gemini_in(user: &Path, cwd: &Path) -> Found {
    // `true`, or the program to run it with (`docker`, `sandbox-exec`).
    let on = |v: &Value| match v {
        Value::Bool(on) => Some(*on),
        Value::String(with) => Some(!matches!(with.as_str(), "" | "false" | "0")),
        Value::Object(options) => options.get("enabled").and_then(Value::as_bool),
        _ => None,
    };
    let read = |path: &Path| {
        json(path).map(|s| match (on(&s["tools"]["sandbox"]), s["security"]["toolSandboxing"].as_bool()) {
            (None, None) => None,
            (whole, commands) => Some(whole == Some(true) || commands == Some(true)),
        })
    };
    let set = read(user)?.unwrap_or(false);
    let project = cwd.join(".gemini").join("settings.json");
    Ok(on_or_off(set && (project == user || read(&project)? != Some(false))))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("codync-own-sandbox-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("a test folder");
            Self(dir)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
            std::fs::write(&path, text).expect("a settings file");
            path
        }

        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn found(found: Found) -> OwnSandbox {
        found.unwrap_or(OwnSandbox::Unknown)
    }

    const ON: OwnSandbox = OwnSandbox::On(By::Settings);

    #[test]
    fn claudes_is_on_only_where_the_user_or_an_administrator_turned_it_on() {
        let dir = Dir::new();
        let (user, work, managed) = (dir.join("user"), dir.join("work"), dir.join("managed.json"));
        let read = |runs| found(claude_in(std::slice::from_ref(&managed), &user, &work, runs));
        assert_eq!(read(Runs::Yes), OwnSandbox::Off, "no settings: off by default");
        dir.write("work/.claude/settings.json", r#"{"sandbox": {"enabled": true}}"#);
        assert_eq!(read(Runs::Yes), OwnSandbox::Off, "a project can't turn the app's sandbox off");
        dir.write("user/settings.json", "{\"sandbox\": {\"enabled\": true} // mine\n}");
        assert_eq!(read(Runs::Yes), ON);
        assert_eq!(read(Runs::No), OwnSandbox::Off, "it doesn't run here");
        assert_eq!(read(Runs::Unsure), OwnSandbox::Unknown);
        dir.write("work/.claude/settings.local.json", r#"{"sandbox": {"enabled": false}}"#);
        assert_eq!(read(Runs::Yes), OwnSandbox::Off, "this folder turns it off, so it wouldn't hold the run");
        dir.write("managed.json", r#"{"sandbox": {"enabled": true}}"#);
        assert_eq!(read(Runs::Yes), ON, "an administrator's wins");
        dir.write("managed.json", "{");
        assert_eq!(read(Runs::Yes), OwnSandbox::Unknown, "unreadable, not off");
    }

    #[test]
    fn codexs_follows_the_mode_the_user_picked_before_its_config() {
        let mode = |id| codex_mode(Some(id));
        assert_eq!(mode("agent-full-access"), Some(FULL_ACCESS));
        for id in ["read-only", "workspace", "agent", "auto"] {
            assert_ne!(mode(id).expect("a preset"), FULL_ACCESS, "{id}");
        }
        assert_eq!(mode(modes::BYPASS), Some(FULL_ACCESS), "another agent's that never asks");
        assert_eq!((codex_mode(None), mode(modes::ASK), mode(modes::APPROVE)), (None, None, None));
        let none = own_sandbox("codex", Some("agent-full-access"), &[], Path::new("/"));
        assert_eq!(none, OwnSandbox::Off, "full access, whatever its config says");
        assert_eq!(own_sandbox("codex", Some("workspace"), &[], Path::new("/")), OwnSandbox::On(By::Mode));
    }

    #[cfg(not(windows))]
    #[test]
    fn codexs_config_sandboxes_unless_it_says_full_access() {
        let dir = Dir::new();
        let (system, user, work) = (dir.join("etc"), dir.join("codex"), dir.join("work/app"));
        let read = || found(codex_in(&system, &user, &work));
        assert_eq!(read(), ON, "its default");
        dir.write("codex/config.toml", "sandbox_mode = \"danger-full-access\"\n");
        assert_eq!(read(), OwnSandbox::Off);
        dir.write("codex/config.toml", "sandbox_mode = \"danger-full-access\"\ndefault_permissions = \":workspace\"\n");
        assert_eq!(read(), ON, "default_permissions wins");
        dir.write("codex/config.toml", "sandbox_mode = \"workspace-write\"\n");
        dir.write("work/.codex/config.toml", "default_permissions = \":danger-full-access\"\n");
        assert_eq!(read(), OwnSandbox::Off, "a project above turns it off");
        dir.write("codex/config.toml", "sandbox_mode = ");
        assert_eq!(read(), OwnSandbox::Unknown);
        dir.write("etc/managed_config.toml", "sandbox_mode = \"read-only\"\n");
        assert_eq!(read(), ON, "an administrator's wins");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn antigravitys_is_on_in_auto_and_off_in_turbo() {
        let dir = Dir::new();
        let env = [("GEMINI_HOME".to_owned(), dir.0.to_string_lossy().into_owned())];
        let read = |mode| own_sandbox("antigravity", mode, &env, Path::new("/"));
        assert_eq!(read(None), OwnSandbox::Off, "an ACP session opens in its default mode");
        assert_eq!(read(Some(modes::AUTO)), OwnSandbox::On(By::Mode));
        dir.write("antigravity-acp/settings.json", r#"{"enableTerminalSandbox": true}"#);
        assert_eq!((read(None), read(Some("default"))), (ON, ON));
        for mode in [modes::BYPASS, "agent-full-access", "yolo"] {
            assert_eq!(read(Some(mode)), OwnSandbox::Off, "Turbo runs without it, even on a handoff");
        }
        assert_eq!(read(Some(modes::APPROVE)), ON, "host approval keeps the CLI settings");
        dir.write("antigravity-acp/settings.json", "[");
        assert_eq!(read(None), OwnSandbox::Unknown);
    }

    #[test]
    fn geminis_is_its_variable_else_its_settings() {
        let dir = Dir::new();
        let work = dir.join("work");
        let user = dir.write("user.json", "{}");
        let read = || found(gemini_in(&user, &work));
        assert_eq!(read(), OwnSandbox::Off);
        for on in [r#"{"tools": {"sandbox": "docker"}}"#, r#"{"security": {"toolSandboxing": true}}"#] {
            dir.write("user.json", on);
            assert_eq!(read(), ON, "{on}");
        }
        dir.write("work/.gemini/settings.json", r#"{"tools": {"sandbox": false}}"#);
        assert_eq!(read(), OwnSandbox::Off);
        let variable = |v: &str| own_sandbox("gemini", None, &[("GEMINI_SANDBOX".into(), v.into())], &work);
        assert_eq!((variable("sandbox-exec"), variable("false")), (ON, OwnSandbox::Off));
    }

    #[test]
    fn an_agent_without_one_has_none_on() {
        assert!(!has_own_sandbox("goose") && has_own_sandbox("codex"));
        assert_eq!(own_sandbox("goose", Some(modes::AUTO), &[], Path::new("/")), OwnSandbox::Off);
    }
}
