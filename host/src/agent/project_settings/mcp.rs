//! The project's `.mcp.json` in the chat: read when the session starts and handed to it with Codync's own servers,
//! each local one run in the project folder through `codync-host mcp project` (`run`), which tells the chat when it
//! doesn't start. A link couldn't do either: Claude Code would start them in the bot's folder, where their relative
//! paths are wrong, and a failed one would just be missing.
//!
//! Names: Codync's servers and the bot's own `.mcp.json` keep theirs; a project server named like one of them is
//! handed over as `project-<name>`. A server the user turned off in Claude Code (the project's settings, or those of
//! the login the chat runs on) isn't handed over.

use codync_agent::project_mcp::{self, ClaudeHome, Server, Transport};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

/// A project server's name and the one the chat knows it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    pub server: Server,
    /// Its name in the session: its own, or `project-<name>` when that was taken.
    pub name: String,
}

/// The servers of `project`'s `.mcp.json` but the ones the user turned off (in the project, or in `claude`: the
/// settings of the Claude Code login the chat runs on), named for a session where `taken` are used already.
/// Unreadable: none, and why. Blocking.
pub(crate) fn servers(
    project: &Path,
    taken: &HashSet<String>,
    claude: Option<&ClaudeHome>,
) -> Result<Vec<Named>, String> {
    let file = project.join(".mcp.json");
    let Ok(text) = std::fs::read_to_string(&file) else { return Ok(Vec::new()) };
    let (servers, skipped) = project_mcp::parse(&text).map_err(|e| format!("its .mcp.json isn't valid JSON: {e}"))?;
    for (name, why) in skipped {
        tracing::info!(server = name, why, "a project MCP server left out");
    }
    let off = project_mcp::disabled(project, claude);
    let mut used: HashSet<String> = taken.iter().map(|n| fold(n)).collect();
    Ok(servers
        .into_iter()
        .filter(|server| !off.contains(&server.name))
        .map(|server| {
            let mut name = server.name.clone();
            let mut n = 1;
            while used.contains(&fold(&name)) {
                n += 1;
                name = if n == 2 { format!("project-{}", server.name) } else { format!("project-{}-{n}", server.name) };
            }
            used.insert(fold(&name));
            Named { server, name }
        })
        .collect())
}

/// Names that differ only in `-` and `_` count as one.
fn fold(name: &str) -> String {
    name.replace('-', "_").to_lowercase()
}

/// The names a project server can't take in `own`'s chat: Codync's, the bot's connectors and its own `.mcp.json`'s.
pub(crate) fn taken(own: &Path, connectors: &[String]) -> HashSet<String> {
    let mut taken: HashSet<String> = crate::mcp::BUILTIN_SERVERS.iter().map(|s| (*s).to_owned()).collect();
    taken.extend(connectors.iter().cloned());
    if let Some((servers, _)) =
        std::fs::read_to_string(own.join(".mcp.json")).ok().and_then(|text| project_mcp::parse(&text).ok())
    {
        taken.extend(servers.into_iter().map(|s| s.name));
    }
    taken
}

/// `named` as an ACP `mcpServers` entry: a local server through `exe mcp project`, its `env` in the wrapper's
/// environment (never its command line, which other users can read); a remote one as itself with its `${VAR}`s
/// filled in from the host's environment.
pub(crate) fn acp(named: &Named, bot: &str, project: &Path, exe: &Path, port: u16) -> Value {
    let var = |name: &str| std::env::var(name).ok();
    let pairs = |map: &std::collections::BTreeMap<String, String>| -> Vec<Value> {
        map.iter().map(|(k, v)| json!({"name": k, "value": project_mcp::expand(v, var)})).collect()
    };
    match &named.server.transport {
        Transport::Stdio { command, args, env } => {
            let port = port.to_string();
            let mut argv: Vec<String> = ["mcp", "project", "--bot", bot, "--name", &named.server.name, "--port", &port]
                .map(str::to_owned)
                .into();
            argv.extend(["--dir".to_owned(), project.to_string_lossy().into_owned()]);
            argv.push("--".into());
            argv.push(command.clone());
            argv.extend(args.iter().cloned());
            let mut vars = vec![json!({"name": "CODYNC_HOME", "value": crate::service::data_dir()})];
            if !env.is_empty() {
                vars.push(
                    json!({"name": super::run::SERVER_ENV, "value": serde_json::to_string(env).unwrap_or_default()}),
                );
            }
            json!({"name": named.name, "command": exe, "args": argv, "env": vars})
        }
        Transport::Http { url, headers } => {
            json!({"type": "http", "name": named.name, "url": project_mcp::expand(url, var), "headers": pairs(headers)})
        }
        Transport::Sse { url, headers } => {
            json!({"type": "sse", "name": named.name, "url": project_mcp::expand(url, var), "headers": pairs(headers)})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_server_named_like_codyncs_or_the_bots_own_gets_a_project_name() {
        let dir = std::env::temp_dir().join(format!("codync-project-mcp-{}", uuid::Uuid::new_v4()));
        let (own, project) = (dir.join("own"), dir.join("project"));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(own.join(".mcp.json"), r#"{"mcpServers": {"db": {"command": "mine"}}}"#).unwrap();
        std::fs::write(
            project.join(".mcp.json"),
            r#"{"mcpServers": {"memory": {"command": "a"}, "db": {"command": "b"},
                "stub": {"command": "c", "env": {"API_KEY": "secret"}},
                "project-db": {"type": "http", "url": "https://x/${NOPE:-mcp}"}, "deploy": {"command": "d"}}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::write(project.join(".claude/settings.local.json"), r#"{"disabledMcpjsonServers": ["deploy"]}"#)
            .unwrap();
        let found = servers(&project, &taken(&own, &["notion".into()]), None).unwrap();
        let names: Vec<(&str, &str)> = found.iter().map(|n| (n.server.name.as_str(), n.name.as_str())).collect();
        assert_eq!(
            names,
            [
                ("memory", "project-memory"),
                ("db", "project-db"),
                ("stub", "stub"),
                ("project-db", "project-project-db")
            ]
        );
        let local = acp(&found[2], "bot-1", &project, Path::new("/bin/codync-host"), 19222);
        let args: Vec<&str> = local["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(args[..8], ["mcp", "project", "--bot", "bot-1", "--name", "stub", "--port", "19222"]);
        assert_eq!(args[args.len() - 2..], ["--", "c"]);
        assert!(!args.iter().any(|a| a.contains("secret")), "env stays off the command line");
        assert_eq!(local["env"][1], json!({"name": super::super::run::SERVER_ENV, "value": r#"{"API_KEY":"secret"}"#}));
        let remote = acp(&found[3], "bot-1", &project, Path::new("/bin/codync-host"), 19222);
        assert_eq!(remote["url"], "https://x/mcp");
        assert_eq!(servers(&dir.join("none"), &HashSet::new(), None).unwrap(), [] as [Named; 0]);
        std::fs::write(project.join(".mcp.json"), "{").unwrap();
        assert!(servers(&project, &HashSet::new(), None).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
