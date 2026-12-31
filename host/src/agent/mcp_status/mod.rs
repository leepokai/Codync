//! The MCP servers an agent brings on one login (`agentMcp`): the account's own (Claude's `claude.ai *`, Codex's ChatGPT
//! apps) and the ones from the user's shared setup, each with its connection state. A login's account decides the
//! first group, so it is asked of the agent run on that login (`claude mcp list`, Codex's `app-server`), never read
//! from the files `agent::gear` scans. The last answer is kept per agent and login (`kv` `mcp.<backend>/<profile>`):
//! reading one takes seconds (about 9 s for Claude Code), so a screen opens on the kept one.

mod claude;
mod codex;

use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{Store, now_ms};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;

/// A kept answer younger than this answers without asking the agent again.
const FRESH_FOR_MS: i64 = 5 * 60 * 1000;
/// Servers kept per answer.
const MAX_SERVERS: usize = 400;

/// Where a server comes from.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Group {
    /// The login's account (Claude's `claude.ai *`, Codex's ChatGPT apps).
    Account,
    /// The user's own setup, plugins included.
    Shared,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum State {
    Connected,
    NeedsAuth,
    Failed,
    /// The agent didn't try it (a folder it doesn't trust yet).
    Unchecked,
    /// Connected on the account but switched off.
    Disabled,
}

/// One server. `detail` is a command or a URL's origin, credentials removed (`gear::public_detail`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Server {
    name: String,
    group: Group,
    state: State,
    detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

/// Why a read failed, for analytics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// The agent's CLI isn't installed, or checks are off.
    Unavailable,
    Failed,
}

impl Failure {
    fn word(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::Failed => "failed",
        }
    }
}

/// Whether `backend` can tell its login's MCP servers.
pub fn supported(backend: &str) -> bool {
    matches!(backend, "claude" | "codex")
}

/// `{supported, checkedAt, servers: [{name, group, state, detail, reason?}]}` for `backend` on `login_profile`. A kept
/// answer comes at once (one older than [`FRESH_FOR_MS`] is read again behind it); `refresh` and no kept answer wait for
/// a new read, and a failed read is an error that keeps the old answer.
pub async fn agent_mcp(hub: &Arc<Hub>, backend: &str, login_profile: Option<&str>, refresh: bool) -> Result<Value> {
    if !supported(backend) {
        return Ok(json!({"supported": false, "checkedAt": 0, "servers": []}));
    }
    let login_profile = login_profile.filter(|s| !s.is_empty());
    let kept = (!refresh).then(|| Kept::read(&hub.store, backend, login_profile)).flatten();
    match kept {
        Some(kept) if kept.is_fresh() => Ok(kept.answer()),
        Some(kept) => {
            let (hub, backend, profile) = (hub.clone(), backend.to_owned(), login_profile.map(str::to_owned));
            tokio::spawn(async move { fetch(&hub, &backend, profile.as_deref(), true).await });
            Ok(kept.answer())
        }
        None => fetch(hub, backend, login_profile, false).await,
    }
}

/// One read, shared with the asks for the same agent and login meanwhile, kept when it worked.
async fn fetch(hub: &Arc<Hub>, backend: &str, login_profile: Option<&str>, background: bool) -> Result<Value> {
    let read = async {
        let started = Instant::now();
        let read = read_agent(hub, backend, login_profile).await;
        report(hub, backend, background, started, &read);
        let kept = read.map_err(|(_, error)| error)?;
        kept.save(&hub.store, backend, login_profile);
        Ok(kept.answer())
    };
    Box::pin(hub.mcp_views.get(backend, login_profile, Box::pin(read))).await
}

async fn read_agent(
    hub: &Arc<Hub>,
    backend: &str,
    login_profile: Option<&str>,
) -> Result<Kept, (Failure, anyhow::Error)> {
    let failed = |e| (Failure::Failed, e);
    let is_api_key = crate::agent::login_profiles::reads_vault(&hub.store, backend, login_profile);
    crate::agent::auth::open_vault(hub, backend, login_profile).await.map_err(failed)?;
    // The environment an agent start gets (settings saved for the agent too, its homes included); the grants live
    // until the read is done.
    let (env, _grants) = crate::agent::auth::launch_env(&hub.store, backend, login_profile).map_err(failed)?;
    // The slot gets the user's setup first, as an agent's start would give it, and can't be removed meanwhile.
    let _running = crate::agent::login_profiles::prepare(hub, backend, login_profile).await.map_err(failed)?;
    let (servers, account_read) = match backend {
        "claude" => claude::read(env).await.map(|servers| (servers, true)),
        "codex" => codex::read(env, !is_api_key).await,
        _ => Err((Failure::Failed, anyhow::anyhow!("no MCP view for `{backend}`"))),
    }?;
    let mut answer = merge(servers, account_read, Kept::read(&hub.store, backend, login_profile), now_ms());
    // An API key profile runs on the user's home with no account slot of its own: never attribute the default
    // account's cloud connectors to it.
    if is_api_key {
        answer.servers.retain(|s| s.group != Group::Account);
    }
    answer.servers.truncate(MAX_SERVERS);
    Ok(answer)
}

/// What a read answers. When the account's list failed alone, its last good one stays, never an empty one in its place,
/// still dated when it was read.
fn merge(mut servers: Vec<Server>, account_read: bool, last: Option<Kept>, now: i64) -> Kept {
    match last {
        Some(last) if !account_read => {
            servers.splice(0..0, last.servers.into_iter().filter(|s| s.group == Group::Account));
            Kept { at: last.at, servers }
        }
        _ => Kept { at: now, servers },
    }
}

fn report(hub: &Hub, backend: &str, background: bool, started: Instant, read: &Result<Kept, (Failure, anyhow::Error)>) {
    let mut properties = json!({"agent": backend, "background": background, "seconds": started.elapsed().as_secs()});
    match read {
        Ok(Kept { servers, .. }) => {
            properties["outcome"] = json!("loaded");
            properties["servers"] = json!(servers.len());
            properties["account_servers"] = json!(servers.iter().filter(|s| s.group == Group::Account).count());
        }
        Err((failure, error)) => {
            tracing::info!(backend, error = format!("{error:#}"), "couldn't read the agent's MCP servers");
            properties["outcome"] = json!("failed");
            properties["reason"] = json!(failure.word());
        }
    }
    analytics::capture(hub, Event::AgentMcpRead, properties.as_object().cloned().unwrap_or_default());
}

/// A login was removed: its answer goes with it.
pub fn forget(store: &Store, backend: &str, login_profile: &str) {
    if let Err(e) = store.kv_delete(&key(backend, Some(login_profile))) {
        tracing::warn!(backend, error = format!("{e:#}"), "couldn't forget the MCP servers");
    }
}

/// A login just signed in (or updated its keys): drop any kept answer so the next open reads its new connectors.
pub fn signed_in(store: &Store, backend: &str, login_profile: Option<&str>) {
    let login_profile = login_profile.filter(|s| !s.is_empty());
    if let Err(e) = store.kv_delete(&key(backend, login_profile)) {
        tracing::warn!(backend, error = format!("{e:#}"), "couldn't clear the MCP servers after sign-in");
    }
}

/// The launch override is independent of whether we can list servers for this login.
/// Clients translate this explanation when the user turns off the bot's switch.
fn off_hint(id: &str) -> &'static str {
    match id {
        "claude" => "Claude Code skips account connectors. Built-in tools may remain.",
        "codex" => "Codex disables entire plugins, including their other features.",
        "copilot" => "Copilot plugins can still load MCP servers.",
        "opencode" | "kilo" => "Managed settings may still load MCP servers.",
        "grok" | "vibe" => "Servers in config.toml may still load.",
        "omp" => "Servers listed in mcp.acpServers may still load.",
        _ => "This agent may still load all its MCP servers.",
    }
}

pub fn annotate(agents: &mut [Value]) {
    for agent in agents {
        if let Some(obj) = agent.as_object_mut()
            && let Some(id) = obj.get("id").and_then(Value::as_str)
        {
            let lists_servers = supported(id);
            let hint = off_hint(id);
            obj.insert("agentMcpOffHint".into(), json!(hint));
            if lists_servers {
                obj.insert("agentMcp".into(), json!(true));
            }
        }
    }
}

fn key(backend: &str, login_profile: Option<&str>) -> String {
    format!("mcp.{backend}/{}", login_profile.unwrap_or_default())
}

/// A kept answer and when it was read.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Kept {
    at: i64,
    servers: Vec<Server>,
}

impl Kept {
    /// None when there isn't one or the row doesn't read as one.
    fn read(store: &Store, backend: &str, login_profile: Option<&str>) -> Option<Self> {
        serde_json::from_str(&store.kv_get(&key(backend, login_profile))?).ok()
    }

    fn save(&self, store: &Store, backend: &str, login_profile: Option<&str>) {
        let row = serde_json::to_string(self).expect("a kept MCP answer is plain data");
        if let Err(e) = store.kv_set(&key(backend, login_profile), &row) {
            tracing::warn!(backend, error = format!("{e:#}"), "couldn't keep the MCP servers");
        }
    }

    fn is_fresh(&self) -> bool {
        now_ms() - self.at <= FRESH_FOR_MS
    }

    fn answer(&self) -> Value {
        json!({"supported": true, "checkedAt": self.at, "servers": self.servers})
    }
}

/// The text of a server's detail with credentials removed and cut to a line.
fn public_detail(text: &str) -> String {
    crate::agent::gear::public_detail(text)
}

/// A failure or status reason with URL secrets and tokens removed and cut to a line.
fn public_reason(text: &str) -> String {
    crate::agent::gear::public_reason(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_answer_reads_back_and_junk_does_not() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("memory store");
        assert!(Kept::read(&store, "claude", None).is_none());
        let kept = Kept {
            at: 5,
            servers: vec![Server {
                name: "claude.ai Gmail".into(),
                group: Group::Account,
                state: State::NeedsAuth,
                detail: "https://mail.example".into(),
                reason: None,
            }],
        };
        kept.save(&store, "claude", Some("work"));
        assert_eq!(Kept::read(&store, "claude", Some("work")), Some(kept));
        assert!(Kept::read(&store, "claude", None).is_none(), "another login keeps its own");
        store.kv_set(&key("claude", None), "not json").expect("set");
        assert!(Kept::read(&store, "claude", None).is_none());
    }

    #[test]
    fn a_failed_account_list_keeps_the_last_one_and_its_time() {
        let server = |name: &str, group| Server {
            name: name.into(),
            group,
            state: State::Connected,
            detail: String::new(),
            reason: None,
        };
        let last =
            || Some(Kept { at: 5, servers: vec![server("Gmail", Group::Account), server("old", Group::Shared)] });
        let new = || vec![server("new", Group::Shared)];

        let servers = vec![server("Gmail", Group::Account), server("new", Group::Shared)];
        assert_eq!(merge(new(), false, last(), 9), Kept { at: 5, servers });
        assert_eq!(merge(new(), true, last(), 9), Kept { at: 9, servers: new() });
        assert_eq!(merge(new(), false, None, 9), Kept { at: 9, servers: new() });
    }

    #[test]
    fn only_claude_and_codex_have_a_view() {
        assert!(supported("claude") && supported("codex"));
        assert!(!supported("gemini") && !supported("custom"));
        let mut agents = vec![json!({"id": "claude"}), json!({"id": "codex"}), json!({"id": "gemini"})];
        annotate(&mut agents);
        assert_eq!(agents[0]["agentMcp"], json!(true));
        assert_eq!(agents[1]["agentMcp"], json!(true));
        assert!(agents[2].get("agentMcp").is_none());
        assert_eq!(agents[0]["agentMcpOffHint"], "Claude Code skips account connectors. Built-in tools may remain.");
        assert_eq!(agents[1]["agentMcpOffHint"], "Codex disables entire plugins, including their other features.");
        assert_eq!(agents[2]["agentMcpOffHint"], "This agent may still load all its MCP servers.");
    }

    #[test]
    fn forget_and_signed_in_clear_the_kept_answer() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("memory store");
        let kept = Kept { at: now_ms(), servers: Vec::new() };
        kept.save(&store, "claude", None);
        kept.save(&store, "claude", Some("work"));
        signed_in(&store, "claude", None);
        assert!(Kept::read(&store, "claude", None).is_none());
        assert!(Kept::read(&store, "claude", Some("work")).is_some());
        forget(&store, "claude", "work");
        assert!(Kept::read(&store, "claude", Some("work")).is_none());
    }

    #[tokio::test]
    async fn unsupported_backends_and_fresh_cache_answer_without_running_the_agent() {
        let dir = std::env::temp_dir().join(format!("codync-mcp-status-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = Store::open(std::path::Path::new(":memory:")).expect("memory store");
        let identity = crate::remote::identity::Identity::load_or_create(&dir).expect("identity");
        let hub = Hub::new(store, "mcp-unit".into(), identity, "test".into(), 0);

        let unsup = agent_mcp(&hub, "gemini", None, false).await.expect("unsupported");
        assert_eq!(unsup["supported"], json!(false));

        let kept = Kept {
            at: now_ms(),
            servers: vec![Server {
                name: "claude.ai Gmail".into(),
                group: Group::Account,
                state: State::Connected,
                detail: "https://mail.example".into(),
                reason: None,
            }],
        };
        kept.save(&hub.store, "claude", None);
        let hit = agent_mcp(&hub, "claude", None, false).await.expect("cache hit");
        assert_eq!(hit["supported"], json!(true));
        assert_eq!(hit["servers"].as_array().map(Vec::len), Some(1));
        let _ = std::fs::remove_dir_all(dir);
    }
}
