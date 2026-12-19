//! Each agent's own keep-warm pings: requests it sends while a session waits, only to keep the provider's prompt
//! cache from expiring. Which agents send them, whether an app can turn them off or on for one process, and what the
//! user set in the agent's own config, which an app leaves as it is.
//!
//! - pi: `cacheWarming` (`off`/`streaming`/`idle`, default `idle`), in its global `settings.json` only; turned off per
//!   process by the app's pi extension ([`crate::pi::warming_var`]).
//!   <https://github.com/earendil-works/pi/blob/main/docs/settings.md>
//! - oh-my-pi: `providers.cacheWarming` (default `idle`) and `providers.anthropic.cacheKeepalive` (default `true`),
//!   in `config.yml` (global, or the project's `.omp/`); turned off per process by an overlay file the app owns
//!   (`PI_CONFIG_FILES`), which ranks above both, so only where the user set neither.
//!   <https://github.com/can1357/oh-my-pi/blob/main/docs/settings.md>
//! - OpenCode: `warming` (default off), in `opencode.json(c)`; turned on per process through
//!   `OPENCODE_CONFIG_CONTENT`. <https://opencode.ai/docs/warming>
//! - Factory Droid: `anthropicConversationCacheMode` (`5m`/`1h`/`5m-1h-keepalive`), in `.factory/settings(.local).json`.
//!   Its default is undocumented, so an app reads it but never sets it.
//! - Hermes Agent and Devin: always on for ACP sessions, with no setting to turn them off (Hermes' developer guide:
//!   "no config key"; Devin's comes from its server).

use crate::user_config::{json_file, var, yaml_file};
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::Path;

/// Whether an app can set an agent's pings for one process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// It can: off, or on.
    Switch,
    /// The agent keeps its own: an app can only show them.
    Agent,
}

/// What agent `id`'s pings are, where it sends any.
pub fn control(id: &str) -> Option<Control> {
    match id {
        "pi" | "omp" | "opencode" => Some(Control::Switch),
        "droid" | "hermes" | "devin" => Some(Control::Agent),
        _ => None,
    }
}

/// Whether agent `id` pings by its own default; none where that isn't known (Droid).
pub fn default_on(id: &str) -> Option<bool> {
    match id {
        "pi" | "omp" | "hermes" | "devin" => Some(true),
        "opencode" => Some(false),
        _ => None,
    }
}

const OMP_OVERLAY: &str = "PI_CONFIG_FILES";
const OPENCODE_CONFIG: &str = "OPENCODE_CONFIG_CONTENT";

/// Blocking: whether the user's own config for agent `id` sets its pings (on or off), for a process started with `env`
/// in `cwd`; none where it doesn't, and an app may set them.
pub fn users_own(id: &str, env: &[(String, String)], cwd: &Path) -> Option<bool> {
    let home = dirs::home_dir();
    match id {
        "pi" => {
            let dir = var(env, "PI_CODING_AGENT_DIR").or_else(|| Some(home?.join(".pi").join("agent")))?;
            let mode = json_file(&dir.join("settings.json"))?;
            mode["cacheWarming"].as_str().map(|m| m != "off")
        }
        "omp" => {
            // The user's own overlays rank above the rest.
            let overlays = var(env, OMP_OVERLAY).map(|v| std::env::split_paths(&v).collect::<Vec<_>>());
            let global = var(env, "PI_CODING_AGENT_DIR").or_else(|| Some(home?.join(".omp").join("agent")));
            let files = overlays
                .into_iter()
                .flatten()
                .chain(global.into_iter().flat_map(|d| [d.join("config.yml"), d.join("config.yaml")]))
                .chain([cwd.join(".omp").join("config.yml"), cwd.join(".omp").join("config.yaml")]);
            files.filter_map(|f| yaml_file(&f)).find_map(|c| omp_pings(&c))
        }
        "opencode" => {
            let content = env.iter().find(|(k, _)| k == OPENCODE_CONFIG).map(|(_, v)| v.clone());
            let content = content.or_else(|| std::env::var(OPENCODE_CONFIG).ok());
            if let Some(own) = content.and_then(|c| serde_json::from_str(&c).ok()).and_then(|c| opencode_pings(&c)) {
                return Some(own);
            }
            let user = var(env, "XDG_CONFIG_HOME").or_else(|| Some(home?.join(".config")));
            let files = user
                .into_iter()
                .flat_map(|d| [d.join("opencode").join("opencode.json"), d.join("opencode").join("opencode.jsonc")])
                .chain(
                    ["opencode.json", "opencode.jsonc", ".opencode/opencode.json", ".opencode/opencode.jsonc"]
                        .map(|f| cwd.join(f)),
                );
            files.filter_map(|f| json_file(&f)).find_map(|c| opencode_pings(&c))
        }
        "droid" => {
            let user = home.map(|h| h.join(".factory"));
            let dirs = [cwd.join(".factory")].into_iter().chain(user);
            dirs.flat_map(|d| [d.join("settings.local.json"), d.join("settings.json")])
                .filter_map(|f| json_file(&f))
                .find_map(|s| s["anthropicConversationCacheMode"].as_str().map(|m| m == "5m-1h-keepalive"))
        }
        _ => None,
    }
}

/// Blocking: sets agent `id`'s pings `on` for one process through its environment `env`, with any file it needs
/// written in `dir` (a folder of the app's own). Only where [`control`] is [`Control::Switch`] and [`users_own`] is
/// none; an agent already pinging as asked gets nothing. What the process would have had in the variable it uses
/// (other overlays, the rest of an inline config) is kept; an inline config that isn't a JSON object is left as it is.
pub fn apply(id: &str, on: bool, app: &str, env: &mut Vec<(String, String)>, dir: &Path) -> Result<()> {
    match (id, on) {
        ("pi", false) => set(env, crate::pi::warming_var(app), "off".into()),
        ("omp", false) => {
            let file = dir.join("omp-no-cache-warming.yml");
            write_whole(&file, "providers:\n  cacheWarming: off\n  anthropic:\n    cacheKeepalive: false\n")?;
            let theirs = var(env, OMP_OVERLAY).map(|v| std::env::split_paths(&v).collect::<Vec<_>>());
            let files = std::env::join_paths(theirs.into_iter().flatten().chain([file]))
                .context("an overlay path holds the list separator")?;
            set(env, OMP_OVERLAY.into(), files.to_string_lossy().into_owned());
        }
        ("opencode", true) => {
            let theirs = env.iter().find(|(k, _)| k == OPENCODE_CONFIG).map(|(_, v)| v.clone());
            let theirs = theirs.or_else(|| std::env::var(OPENCODE_CONFIG).ok()).filter(|c| !c.trim().is_empty());
            let mut config = match theirs {
                None => Value::Object(serde_json::Map::new()),
                Some(c) => match serde_json::from_str::<Value>(&c) {
                    Ok(config @ Value::Object(_)) => config,
                    _ => return Ok(()),
                },
            };
            config["warming"] = Value::Bool(true);
            set(env, OPENCODE_CONFIG.into(), config.to_string());
        }
        _ => {}
    }
    Ok(())
}

/// Sets variable `name` in `env`, in place of any value it had there.
fn set(env: &mut Vec<(String, String)>, name: String, value: String) {
    env.retain(|(k, _)| *k != name);
    env.push((name, value));
}

/// oh-my-pi's pings in one of its config files: off when either kind is off, on when either is on.
fn omp_pings(config: &Value) -> Option<bool> {
    let providers = &config["providers"];
    let warming = providers["cacheWarming"].as_str().map(|m| m != "off");
    let keepalive = providers["anthropic"]["cacheKeepalive"].as_bool();
    match (warming, keepalive) {
        (None, None) => None,
        (w, k) => Some(w.unwrap_or(true) && k.unwrap_or(true)),
    }
}

/// OpenCode's warming in one of its config files: at the top, or on any provider's model.
fn opencode_pings(config: &Value) -> Option<bool> {
    let on = |w: &Value| match w {
        Value::Bool(b) => Some(*b),
        Value::Object(_) => Some(true),
        _ => None,
    };
    on(&config["warming"]).or_else(|| {
        let providers = config["provider"].as_object()?;
        let mut models = providers.values().filter_map(|p| p["models"].as_object()).flat_map(|m| m.values());
        models.find_map(|m| on(&m["cache"]["warming"]))
    })
}

/// Written aside and renamed: a process reading it at the same moment never sees half of it.
fn write_whole(file: &Path, text: &str) -> Result<()> {
    let dir = file.parent().context("file has no folder")?;
    std::fs::create_dir_all(dir)?;
    let partial = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&partial, text).with_context(|| format!("writing {}", partial.display()))?;
    std::fs::rename(&partial, file).with_context(|| format!("writing {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-agent-warming-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn only_agents_that_ping_have_a_control() {
        assert_eq!(control("pi"), Some(Control::Switch));
        assert_eq!(control("hermes"), Some(Control::Agent));
        for none in ["claude", "codex", "gemini", "qwen"] {
            assert_eq!(control(none), None, "{none}");
        }
        assert_eq!(default_on("droid"), None, "undocumented");
    }

    #[test]
    fn pi_reads_its_own_settings_and_is_turned_off_by_its_extension() {
        let dir = scratch();
        let env = vec![("PI_CODING_AGENT_DIR".to_owned(), dir.to_string_lossy().into_owned())];
        assert_eq!(users_own("pi", &env, &dir), None, "no settings file");
        std::fs::write(dir.join("settings.json"), r#"{"theme": "dark"}"#).expect("write");
        assert_eq!(users_own("pi", &env, &dir), None, "not set");
        std::fs::write(dir.join("settings.json"), r#"{"cacheWarming": "off"}"#).expect("write");
        assert_eq!(users_own("pi", &env, &dir), Some(false));
        std::fs::write(dir.join("settings.json"), r#"{"cacheWarming": "streaming"}"#).expect("write");
        assert_eq!(users_own("pi", &env, &dir), Some(true));

        let mut env = Vec::new();
        apply("pi", false, "codync", &mut env, &dir).expect("applied");
        assert_eq!(env, [("CODYNC_PI_CACHE_WARMING".to_owned(), "off".to_owned())]);
        let mut env = Vec::new();
        apply("pi", true, "codync", &mut env, &dir).expect("applied");
        assert!(env.is_empty(), "on is pi's own default");
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn oh_my_pi_gets_an_overlay_only_where_the_user_set_neither_kind() {
        let dir = scratch();
        let (global, project) = (dir.join("agent"), dir.join("work"));
        std::fs::create_dir_all(project.join(".omp")).expect("dir");
        let env = vec![("PI_CODING_AGENT_DIR".to_owned(), global.to_string_lossy().into_owned())];
        assert_eq!(users_own("omp", &env, &project), None);
        std::fs::write(project.join(".omp/config.yml"), "providers:\n  anthropic:\n    cacheKeepalive: false\n")
            .expect("write");
        assert_eq!(users_own("omp", &env, &project), Some(false), "the project's own");
        std::fs::create_dir_all(&global).expect("dir");
        std::fs::write(global.join("config.yml"), "providers:\n  cacheWarming: idle\n").expect("write");
        assert_eq!(users_own("omp", &env, &project), Some(true), "the global file first");

        let mut env = Vec::new();
        apply("omp", false, "codync", &mut env, &dir).expect("applied");
        let overlay: Value = yaml_file(Path::new(&env[0].1)).expect("yaml");
        assert_eq!(env[0].0, OMP_OVERLAY);
        assert_eq!(omp_pings(&overlay), Some(false));
        assert_eq!(overlay["providers"]["anthropic"]["cacheKeepalive"], json!(false));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn opencode_is_turned_on_only_and_reads_warming_on_a_model_too() {
        assert_eq!(opencode_pings(&json!({"warming": false})), Some(false));
        assert_eq!(opencode_pings(&json!({"warming": {"interval": 240}})), Some(true));
        let on_model = json!({"provider": {"anthropic": {"models": {"x": {"cache": {"warming": true}}}}}});
        assert_eq!(opencode_pings(&on_model), Some(true));
        assert_eq!(opencode_pings(&json!({"model": "x"})), None);
        let dir = scratch();
        std::fs::write(dir.join("opencode.jsonc"), "{\n  // warm it\n  \"warming\": true, \"u\": \"http://x\"\n}")
            .expect("write");
        assert_eq!(
            users_own("opencode", &[("XDG_CONFIG_HOME".into(), dir.join("none").to_string_lossy().into())], &dir),
            Some(true)
        );
        let mut env = Vec::new();
        apply("opencode", false, "codync", &mut env, &dir).expect("applied");
        assert!(env.is_empty(), "off is OpenCode's own default");
        apply("opencode", true, "codync", &mut env, &dir).expect("applied");
        assert_eq!(env[0], (OPENCODE_CONFIG.to_owned(), r#"{"warming":true}"#.to_owned()));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn turning_pings_on_or_off_keeps_the_rest_of_the_users_variable() {
        let dir = scratch();
        let provider = r#"{"provider":{"mine":{"npm":"x"}},"model":"mine/m"}"#;
        let mut env = vec![(OPENCODE_CONFIG.to_owned(), provider.to_owned())];
        assert_eq!(users_own("opencode", &env, &dir), None);
        apply("opencode", true, "codync", &mut env, &dir).expect("applied");
        assert_eq!(env.len(), 1, "replaced, not added: {env:?}");
        let config: Value = serde_json::from_str(&env[0].1).expect("json");
        assert_eq!(config, json!({"provider": {"mine": {"npm": "x"}}, "model": "mine/m", "warming": true}));

        let mut env = vec![(OPENCODE_CONFIG.to_owned(), "not json".to_owned())];
        apply("opencode", true, "codync", &mut env, &dir).expect("applied");
        assert_eq!(env, [(OPENCODE_CONFIG.to_owned(), "not json".to_owned())], "left as it is");

        let theirs = dir.join("theirs.yml");
        std::fs::write(&theirs, "model: x\n").expect("write");
        let mut env = vec![(OMP_OVERLAY.to_owned(), theirs.to_string_lossy().into_owned())];
        apply("omp", false, "codync", &mut env, &dir).expect("applied");
        assert_eq!(env.len(), 1, "replaced, not added: {env:?}");
        let files: Vec<PathBuf> = std::env::split_paths(&env[0].1).collect();
        assert_eq!(files, [theirs, dir.join("omp-no-cache-warming.yml")]);
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn droid_is_read_never_set() {
        let dir = scratch();
        std::fs::create_dir_all(dir.join(".factory")).expect("dir");
        std::fs::write(dir.join(".factory/settings.json"), r#"{"anthropicConversationCacheMode": "5m-1h-keepalive"}"#)
            .expect("write");
        assert_eq!(users_own("droid", &[], &dir), Some(true));
        let mut env = Vec::new();
        apply("droid", false, "codync", &mut env, &dir).expect("applied");
        assert_eq!(env, Vec::<(String, String)>::new());
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}
