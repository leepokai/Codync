//! Claude Code's project MCP file, `.mcp.json`: `{"mcpServers": {"<name>": {...}}}`, a local server by its `command`
//! (`type` `stdio` or none) or a remote one by its `url` (`type` `http` or `sse`). Values may name environment
//! variables as `${VAR}` or `${VAR:-default}`, which Claude Code fills in when it starts the server ([`expand`]).

use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// How a server is reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transport {
    /// A program the agent starts, talking on its stdin and stdout.
    Stdio { command: String, args: Vec<String>, env: BTreeMap<String, String> },
    /// A server at `url` over streamable HTTP.
    Http { url: String, headers: BTreeMap<String, String> },
    /// A server at `url` over server-sent events.
    Sse { url: String, headers: BTreeMap<String, String> },
}

/// One server of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub transport: Transport,
}

/// A server left out of the file and why.
pub type Skipped = (String, String);

/// The servers `text` names, in the file's order. A server Claude Code wouldn't start (no `command` or `url`, an
/// unknown `type`) is left out with why, in the second list.
pub fn parse(text: &str) -> Result<(Vec<Server>, Vec<Skipped>), serde_json::Error> {
    let file: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    let mut servers = Vec::new();
    let mut skipped = Vec::new();
    for (name, entry) in file["mcpServers"].as_object().into_iter().flatten() {
        match transport(entry) {
            Ok(transport) => servers.push(Server { name: name.clone(), transport }),
            Err(why) => skipped.push((name.clone(), why)),
        }
    }
    Ok((servers, skipped))
}

fn transport(entry: &Value) -> Result<Transport, String> {
    let strings = |key: &str| -> BTreeMap<String, String> {
        entry[key]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
            .collect()
    };
    let url = || entry["url"].as_str().map(str::to_owned).ok_or_else(|| "it has no url".to_owned());
    match entry["type"].as_str() {
        None | Some("stdio") => {
            let command = entry["command"].as_str().ok_or("it has no command")?.to_owned();
            let args = entry["args"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned);
            Ok(Transport::Stdio { command, args: args.collect(), env: strings("env") })
        }
        Some("http") => Ok(Transport::Http { url: url()?, headers: strings("headers") }),
        Some("sse") => Ok(Transport::Sse { url: url()?, headers: strings("headers") }),
        Some(other) => Err(format!("its type {other:?} isn't one Claude Code starts")),
    }
}

/// Where a Claude Code login keeps the user's own settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeHome {
    /// The computer's default: `<home>/.claude/settings.json` and `<home>/.claude.json`.
    Default(PathBuf),
    /// A `CLAUDE_CONFIG_DIR` (a login profile's folder): `settings.json` and `.claude.json` inside it.
    ConfigDir(PathBuf),
}

impl ClaudeHome {
    pub(crate) fn settings(&self) -> PathBuf {
        match self {
            Self::Default(home) => home.join(".claude/settings.json"),
            Self::ConfigDir(dir) => dir.join("settings.json"),
        }
    }

    /// Where `/mcp` keeps each project's choices.
    fn state(&self) -> PathBuf {
        match self {
            Self::Default(home) => home.join(".claude.json"),
            Self::ConfigDir(dir) => dir.join(".claude.json"),
        }
    }

    /// Where Claude Code compacts the model `names` name on its own by this login's `settings.json`
    /// ([`own_compact_window`](crate::acp::claude::own_compact_window)). Blocking: it reads the file.
    pub fn own_compact_window(&self, names: &[&str]) -> Option<u64> {
        crate::acp::claude::own_compact_window(&read_json(&self.settings()), names)
    }

    /// What a job opened without this login's `settings.json` still needs of it. Blocking: it reads the file.
    pub fn job_settings(&self) -> JobSettings {
        let Value::Object(mut settings) = read_json(&self.settings()) else { return JobSettings::default() };
        let model = settings.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()).map(str::to_owned);
        let mut env = match settings.remove("env") {
            Some(Value::Object(env)) => env,
            _ => serde_json::Map::new(),
        };
        env.retain(|_, value| value.is_string());
        JobSettings { env, model }
    }
}

/// The parts of a login's `settings.json` a job opened without it (`settingSources: []`) still needs.
#[derive(Debug, Default)]
pub struct JobSettings {
    /// The variables its `env` sets (a gateway's `ANTHROPIC_BASE_URL` and token), which Claude Code adds to its
    /// environment; only the ones with a string value.
    pub env: serde_json::Map<String, Value>,
    /// The model it picks (`model`), which Claude Code runs when nothing else names one.
    pub model: Option<String>,
}

/// `file` as JSON; null when it is missing or doesn't parse.
fn read_json(file: &Path) -> Value {
    std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// The project servers the user turned off in Claude Code (`disabledMcpjsonServers`), which it doesn't start: in the
/// project's `.claude/settings.json` and `.claude/settings.local.json`, and the login's (`user`) `settings.json` and
/// its `.claude.json`'s entry for the project (where `/mcp` keeps them). Blocking: it reads them.
pub fn disabled(project: &Path, user: Option<&ClaudeHome>) -> HashSet<String> {
    let mut lists = vec![
        read_json(&project.join(".claude/settings.json")),
        read_json(&project.join(".claude/settings.local.json")),
    ];
    if let Some(user) = user {
        lists.push(read_json(&user.settings()));
        lists.push(read_json(&user.state())["projects"][project.to_string_lossy().as_ref()].clone());
    }
    lists
        .iter()
        .flat_map(|settings| settings["disabledMcpjsonServers"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// `text` with each `${VAR}` replaced by `var("VAR")`, and each `${VAR:-default}` by it or, when unset or empty, the
/// default. An unset variable without a default is left as written, as Claude Code leaves it.
pub fn expand(text: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after[..end];
        let (name, default) = inner.split_once(":-").map_or((inner, None), |(n, d)| (n, Some(d)));
        match (var(name).filter(|v| !v.is_empty()), default) {
            (Some(value), _) => out.push_str(&value),
            (None, Some(default)) => out.push_str(default),
            (None, None) => out.push_str(&rest[start..=start + 2 + end]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_local_and_remote_servers_and_says_why_one_is_left_out() {
        let text = json!({"mcpServers": {
            "db": {"command": "node", "args": ["./mcp/db.js", "--ro"], "env": {"DB": "${DB_URL}"}},
            "docs": {"type": "http", "url": "https://docs.example/mcp", "headers": {"Authorization": "Bearer ${TOKEN}"}},
            "events": {"type": "sse", "url": "https://events.example/sse"},
            "broken": {"type": "ws", "url": "wss://x"},
            "empty": {}
        }})
        .to_string();
        let (servers, skipped) = parse(&format!("\u{feff}{text}")).expect("parses");
        let names: Vec<&str> = servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["db", "docs", "events"]);
        assert_eq!(
            servers[0].transport,
            Transport::Stdio {
                command: "node".into(),
                args: vec!["./mcp/db.js".into(), "--ro".into()],
                env: [("DB".to_owned(), "${DB_URL}".to_owned())].into(),
            }
        );
        let skipped: Vec<&str> = skipped.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(skipped, ["broken", "empty"]);
        assert!(parse("not json").is_err());
    }

    #[test]
    fn reads_the_servers_turned_off_in_each_settings_file() {
        let dir = std::env::temp_dir().join(format!("codync-agent-mcp-off-{}", uuid::Uuid::new_v4()));
        let (project, home) = (dir.join("project"), dir.join("home"));
        std::fs::create_dir_all(project.join(".claude")).expect("project");
        std::fs::create_dir_all(home.join(".claude")).expect("home");
        let off = |names: &[&str]| json!({"disabledMcpjsonServers": names}).to_string();
        std::fs::write(project.join(".claude/settings.local.json"), off(&["deploy"])).expect("local");
        std::fs::write(home.join(".claude/settings.json"), off(&["db"])).expect("user");
        let projects = json!({"projects": {project.to_string_lossy(): {"disabledMcpjsonServers": ["slack"]}}});
        std::fs::write(home.join(".claude.json"), projects.to_string()).expect("claude.json");
        let names = |set: HashSet<String>| -> Vec<String> {
            let mut names: Vec<String> = set.into_iter().collect();
            names.sort();
            names
        };
        assert_eq!(names(disabled(&project, Some(&ClaudeHome::Default(home.clone())))), ["db", "deploy", "slack"]);
        assert_eq!(names(disabled(&project, None)), ["deploy"]);
        // A login profile's folder: its own settings and `.claude.json`, not the default login's.
        let profile = dir.join("profile");
        std::fs::create_dir_all(&profile).expect("profile");
        std::fs::write(profile.join("settings.json"), off(&["docs"])).expect("profile settings");
        let projects = json!({"projects": {project.to_string_lossy(): {"disabledMcpjsonServers": ["jira"]}}});
        std::fs::write(profile.join(".claude.json"), projects.to_string()).expect("profile claude.json");
        assert_eq!(names(disabled(&project, Some(&ClaudeHome::ConfigDir(profile)))), ["deploy", "docs", "jira"]);
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn reads_the_string_variables_of_a_logins_settings_env() {
        let dir = std::env::temp_dir().join(format!("codync-agent-settings-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("profile");
        let home = ClaudeHome::ConfigDir(dir.clone());
        let none = home.job_settings();
        assert!(none.env.is_empty());
        assert_eq!(none.model, None);
        let settings = json!({"model": "gw-model", "env": {"ANTHROPIC_BASE_URL": "http://gw", "ANTHROPIC_AUTH_TOKEN": "t", "N": 1}});
        std::fs::write(dir.join("settings.json"), settings.to_string()).expect("settings");
        let job = home.job_settings();
        assert_eq!(Value::Object(job.env), json!({"ANTHROPIC_BASE_URL": "http://gw", "ANTHROPIC_AUTH_TOKEN": "t"}));
        assert_eq!(job.model.as_deref(), Some("gw-model"));
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn fills_in_variables_and_defaults_and_leaves_unknown_ones() {
        let var = |name: &str| (name == "HOME").then(|| "/home/me".to_owned());
        assert_eq!(expand("${HOME}/bin:${MISSING:-x}:${MISSING}", var), "/home/me/bin:x:${MISSING}");
        assert_eq!(expand("open ${HOME", var), "open ${HOME");
        assert_eq!(expand("plain", var), "plain");
    }
}
