//! Built-in stdio MCP servers: `chat` sends the user messages, reacts to messages, changes the bot's name and instructions and saves skills; `team` discovers and asks other bots; `manage`
//! creates bots and changes any bot's setup, and `computer` operates the desktop, when enabled. Calls go through authenticated loopback
//! HTTP to the running host, which owns delegation and screen control.

use crate::LockExt;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

pub mod listed;
mod local;
mod push;
mod remote;
pub(crate) mod stderr;
mod tasks;
mod unanswered;
pub use local::serve_local;
pub use remote::serve_remote;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// The protocol versions the `codync` server speaks, newest first (`server/discover`).
const VERSIONS: [&str; 4] = ["2026-07-28", "2025-11-25", PROTOCOL_VERSION, "2025-03-26"];
const CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";

fn non_empty(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|name| !name.is_empty())
}

/// Client name carried on a request: `params.clientInfo.name` on `initialize`, else
/// `_meta["io.modelcontextprotocol/clientInfo"].name` (2026-07-28, or bare `_meta.clientInfo.name`).
fn client_name<'a>(method: &str, params: &'a Value) -> Option<&'a str> {
    let meta = &params["_meta"];
    let from_init = (method == "initialize").then(|| non_empty(&params["clientInfo"]["name"])).flatten();
    from_init.or_else(|| non_empty(&meta[CLIENT_INFO]["name"])).or_else(|| non_empty(&meta["clientInfo"]["name"]))
}

#[derive(Default)]
struct ClientIdentity {
    remembered: Option<String>,
    push_started: bool,
}

impl ClientIdentity {
    /// Latches the first non-empty client name seen on this stdio server, returning the effective
    /// name and whether the network push loop should start now.
    fn observe(
        &mut self,
        server: Server,
        method: &str,
        params: &Value,
        env: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> (String, bool) {
        if self.remembered.is_none()
            && let Some(name) = client_name(method, params)
        {
            self.remembered = Some(name.to_owned());
        }
        let effective = self.remembered.clone().unwrap_or_default();
        let start_push = !self.push_started && matches!(server, Server::Network) && push::wanted(&effective, env);
        if start_push {
            self.push_started = true;
        }
        (effective, start_push)
    }
}

/// A call that may wait for a session's mail, with time for the host to answer.
const WAIT_REPLY: Duration = Duration::from_secs(crate::chat::team::mailbox::WAIT_MAX_SECS + 15);

/// Codync's own MCP servers, by the name a session knows each by (`Actor::mcp_servers` picks the ones a bot gets). No
/// other server of the session (a project's, `agent::project_settings`) takes one of these names.
pub(crate) const BUILTIN_SERVERS: [&str; 10] =
    ["connectors", "chat", "team", "manage", "memory", "routines", "workflows", "computer", "composio", "remote"];

/// The `codync-host mcp` subcommand that serves built-in server `name`: its own name, but `remote`'s
/// (`mcp remote` is a remote connector's).
pub(crate) fn subcommand(name: &str) -> &str {
    if name == "remote" { "remote-work" } else { name }
}

/// ACP `McpServer` for `codync-host mcp <args…> --port <port>`. Its env names the data directory, where the token
/// is: some agents start MCP servers with a filtered environment (Hermes keeps only PATH, HOME and a few more), so a
/// custom `CODYNC_HOME` wouldn't reach the server otherwise.
pub fn acp_server(name: &str, exe: &std::path::Path, args: &[&str], port: u16) -> Value {
    let port = port.to_string();
    let args: Vec<&str> = ["mcp"].into_iter().chain(args.iter().copied()).chain(["--port", &port]).collect();
    json!({
        "name": name, "command": exe, "args": args,
        "env": [{"name": "CODYNC_HOME", "value": crate::service::data_dir()}],
    })
}

/// Codync's MCP servers; the `server` of `tool_call_unanswered`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Server {
    Chat,
    Connectors,
    Routines,
    Workflows,
    Computer,
    Team,
    Manage,
    Memory,
    Composio,
    /// For coding agents' sessions on this computer that aren't Codync bots (`bot` is empty).
    Network,
    /// `remote`: the bot's tools on the user's other computers.
    RemoteWork,
}

const INSTRUCTIONS: &str = "Operate this computer's apps like a person would, in the background where you can: \
find the window (list_windows, list_apps, launch_app), look at it (get_window_state: its controls and a screenshot), \
act on a control by its element_token, then look again. Use pixel coordinates only for what has no control. \
Never type a password yourself: use type_login with a saved login (request_login asks the user for one). \
Don't approve payments: ask the user to do that from their phone.";

/// An outside app's token for the `codync` server (`codync-host mcp network --token`), sent with each of its calls.
static APP_TOKEN: OnceLock<String> = OnceLock::new();

/// Serves the `codync` server for a session on this computer, with an outside app's `token` when it has one.
pub async fn serve_network(port: u16, token: Option<String>) -> Result<()> {
    if let Some(token) = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
        // Set once, as the process starts: there is no earlier value to keep.
        let _ = APP_TOKEN.set(token);
    }
    serve(String::new(), port, Server::Network).await
}

/// The token to call the host with: a sandboxed session's own (`sandbox::TOKEN_ENV`; the data folder is hidden
/// there), else the computer's.
pub(crate) fn local_token() -> String {
    std::env::var(crate::sandbox::TOKEN_ENV)
        .ok()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| std::fs::read_to_string(crate::service::data_dir().join("token")).unwrap_or_default())
}

/// Serves MCP on stdio until the agent closes it.
pub async fn serve(bot: String, port: u16, server: Server) -> Result<()> {
    let token = local_token();
    let token: Arc<str> = token.trim().into();
    let bot: Arc<str> = bot.into();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    // Requests run side by side (a manage approval can take minutes); their replies share stdout. A read of the
    // session's mailbox is acknowledged once its reply is written (`Ack`), so mail a dead agent never got comes back.
    let (replies, mut outbox) = mpsc::unbounded_channel::<(Value, Option<Ack>)>();
    let writer_token = token.clone();
    tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some((msg, ack)) = outbox.recv().await {
            let mut line = serde_json::to_vec(&msg)?;
            line.push(b'\n');
            out.write_all(&line).await?;
            out.flush().await?;
            if let Some(Ack { params, body }) = ack {
                let token = writer_token.clone();
                tokio::spawn(async move { send(port, &token, Server::Network, &params, body).await });
            }
        }
        anyhow::Ok(())
    });
    let (name, instructions, available_tools) = match server {
        Server::Connectors => {
            ("codync-connectors", crate::market::requests::INSTRUCTIONS.to_owned(), crate::market::requests::tools())
        }
        // Listed by the host: they depend on this computer's driver.
        Server::Computer => ("codync-computer", INSTRUCTIONS.to_owned(), Value::Null),
        Server::Routines => ("codync-routines", crate::routines::INSTRUCTIONS.to_owned(), crate::routines::tools()),
        Server::Workflows => {
            ("codync-workflows", crate::workflows::INSTRUCTIONS.to_owned(), crate::workflows::tool_list())
        }
        Server::Chat => {
            // One text for every chat, as one list (`chat_tools`): how a thread or a plan thread talks is in its own
            // instructions (`context::render`), or in the note a fork gets.
            let told = crate::chat::outbox::BOT_SERVER.to_owned();
            let mut tools = chat_tools();
            // Only the lead bot suggests plan threads; the host refuses any other's call too.
            if LEAD_CHAT.get() != Some(&true)
                && let Some(list) = tools.as_array_mut()
            {
                list.retain(|tool| tool["name"] != crate::chat::work::plan::tools::OPEN);
            }
            ("codync-chat", told, tools)
        }
        Server::Team => ("codync-team", crate::chat::team::INSTRUCTIONS.to_owned(), crate::chat::team::tools()),
        Server::Manage => ("codync-manage", crate::chat::manage::INSTRUCTIONS.to_owned(), crate::chat::manage::tools()),
        Server::Memory => ("codync-memory", crate::chat::memory::INSTRUCTIONS.to_owned(), crate::chat::memory::tools()),
        Server::Composio => {
            ("codync-composio", crate::market::composio::INSTRUCTIONS.to_owned(), crate::market::composio::tools())
        }
        Server::RemoteWork => {
            ("codync-remote", crate::remote_work::tools::INSTRUCTIONS.to_owned(), crate::remote_work::tools::tools())
        }
        // The one server agents that aren't bots add as `codync` (the cloud connector's name too); more tools join it.
        Server::Network => {
            ("codync", crate::chat::team::assistant::INSTRUCTIONS.to_owned(), crate::chat::team::assistant::tools())
        }
    };
    // The client's name from `initialize` or per-request `_meta`: which agent the network server serves.
    let mut client = ClientIdentity::default();
    // Requests still running, by id: a cancelled one stops, and its host call with it (a team change's card expires).
    let mut running = std::collections::HashMap::<String, tokio::task::AbortHandle>::new();
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = msg.get("id").filter(|id| !id.is_null()).cloned() else {
            if msg["method"] == "notifications/cancelled"
                && let Some(request) = running.remove(&msg["params"]["requestId"].to_string())
            {
                request.abort();
            }
            continue; // other notifications (`notifications/initialized`…)
        };
        running.retain(|_, request| !request.is_finished());
        let key = id.to_string();
        let method = msg["method"].as_str().unwrap_or_default();
        let (client_name, start_push) = client.observe(server, method, &msg["params"], |k| std::env::var_os(k));
        if start_push {
            tokio::spawn(push::run(port));
        }
        let (replies, token, bot, available_tools) =
            (replies.clone(), token.clone(), bot.clone(), available_tools.clone());
        let instructions = instructions.clone();
        let request = tokio::spawn(async move {
            let params = &msg["params"];
            let reply = match msg["method"].as_str().unwrap_or_default() {
                "initialize" => {
                    let info = json!({
                        "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION),
                        "capabilities": capabilities(server),
                        "serverInfo": {"name": name, "version": env!("CARGO_PKG_VERSION")},
                        "instructions": instructions,
                    });
                    Ok((info, None))
                }
                // Stateless clients (2026-07-28) ask this instead of `initialize`; the `codync` server alone speaks it.
                "server/discover" if matches!(server, Server::Network) => Ok((
                    json!({"resultType": "complete", "supportedVersions": VERSIONS,
                        "capabilities": capabilities(server), "instructions": instructions,
                        "_meta": {"io.modelcontextprotocol/serverInfo": {"name": name, "version": env!("CARGO_PKG_VERSION")}}}),
                    None,
                )),
                method @ ("tasks/get" | "tasks/update" | "tasks/cancel") if matches!(server, Server::Network) => {
                    tasks::method(port, &token, &client_name, method, params).await.map(|v| (v, None))
                }
                "subscriptions/listen" if matches!(server, Server::Network) => {
                    tasks::listen(port, &token, &client_name, &id, params, &replies).await.map(|v| (v, None))
                }
                "ping" => Ok((json!({}), None)),
                "tools/list" => Ok((
                    match server {
                        Server::Computer => computer_tools(port, &token, &bot).await,
                        _ => json!({"tools": available_tools}),
                    },
                    None,
                )),
                "tools/call" => Ok(match server {
                    Server::Network => network_call(port, &token, &client_name, params).await,
                    _ => (call(port, &token, &bot, params, server).await, None),
                }),
                method => Err(json!({"code": -32601, "message": format!("unknown method {method}")})),
            };
            let _ = replies.send(match reply {
                Ok((result, ack)) => (json!({"jsonrpc": "2.0", "id": id, "result": result}), ack),
                Err(error) => (json!({"jsonrpc": "2.0", "id": id, "error": error}), None),
            });
        });
        running.insert(key, request.abort_handle());
    }
    // The agent is gone: replies still pending have no one to read them.
    Ok(())
}

/// What `server` offers: its tools, and for the `codync` server the Tasks extension.
fn capabilities(server: Server) -> Value {
    match server {
        Server::Network => json!({"tools": {}, "extensions": {tasks::EXTENSION: {}}}),
        _ => json!({"tools": {}}),
    }
}

/// Whose `chat` server it is, for what it lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChatOf {
    Bot,
    /// A thread of the bot's box.
    Thread,
    /// The bot's chat in a group (`chat::group::chats`): another chat of the bot's, with its tools.
    Group,
    /// A thread's side session in a conversation: a thread's tools, none of the box's, and none that talk as the
    /// thread itself (its reply there is its answer).
    ThreadSide,
    /// A plan thread (`chat::work::plan`): it calls its plan tools and what reads, nothing else.
    Plan,
}

/// Set as a `chat` server starts for the lead bot (`--lead`): it lists `open_plan`.
static LEAD_CHAT: OnceLock<bool> = OnceLock::new();

/// Serves the `chat` server for `bot`, the lead bot's when `lead`.
pub async fn serve_chat(bot: String, port: u16, lead: bool) -> Result<()> {
    // Set once, as the process starts: there is no earlier value to keep.
    let _ = LEAD_CHAT.set(lead);
    serve(bot, port, Server::Chat).await
}

impl ChatOf {
    /// Whose `chat` server `bot`'s is, as the host's config says (`BotConfig::plan` for a plan thread).
    pub(crate) fn of_config(cfg: &crate::store::BotConfig) -> Self {
        if cfg.plan { Self::Plan } else { Self::of(&cfg.id) }
    }

    pub(crate) fn of(bot: &str) -> Self {
        if crate::store::is_thread_side_id(bot) {
            Self::ThreadSide
        } else if crate::store::is_group_chat_id(bot) {
            Self::Group
        } else if crate::store::is_side_id(bot) {
            Self::Thread
        } else {
            Self::Bot
        }
    }
}

/// The `chat` server's tools, from each part of the host that answers them: one list for the bot's chat, its threads
/// and its group chats alike, to the byte, as a session forked from another must list its source's (another list reads
/// none of the copied history from the prompt cache: docs/architecture/prompt-format.md#append-only). The host refuses
/// at the call what a chat may not do there (`work::refuse_chat_only`): a plan thread's plan tools are listed for every
/// chat, and a plan thread lists what changes things.
pub(crate) fn chat_tools() -> Value {
    let mut tools = crate::chat::outbox::tools();
    if let Some(list) = tools.as_array_mut() {
        list.extend(crate::chat::artifacts::tools());
        list.extend(crate::chat::profile::tools());
        list.extend(crate::chat::fallbacks::tools());
        list.push(crate::chat::reactions::tool());
        list.push(crate::chat::skills::tool());
        list.extend(crate::dev_servers::tools());
        list.extend(crate::chat::work::tools());
        list.push(crate::chat::work::ask_chat::tool());
        list.extend(crate::chat::work::plan::tools::tools());
    }
    tools
}

/// The `computer` tools the host offers; none when it can't be reached.
async fn computer_tools(port: u16, token: &str, bot: &str) -> Value {
    let res = crate::http()
        .post(format!("http://127.0.0.1:{port}/api/computerTools"))
        .bearer_auth(token)
        .json(&json!({"botId": bot}))
        .timeout(Duration::from_secs(30))
        .send()
        .await;
    match res {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.unwrap_or_else(|_| json!({"tools": []})),
        _ => json!({"tools": []}),
    }
}

/// The call that acknowledges a read of the session's mailbox, made once its result was written.
struct Ack {
    params: Value,
    body: Value,
}

/// A `network` tool call: the host learns which session calls (`network::sessions`). A Codync bot's
/// agent that loads the user's own `codync` server gets nothing from it: the bot has its team tools.
/// A read of its mailbox comes with the call that acknowledges it.
async fn network_call(port: u16, token: &str, client: &str, params: &Value) -> (Value, Option<Ack>) {
    if let Some(refusal) = refuse_bot(std::env::var_os(BOT_ENV)) {
        return (refusal, None);
    }
    let mut body = network_body(client, params).await;
    // A client that declares the Tasks extension on this call may get a task for work that runs on.
    body["tasks"] = tasks::declared(&params["_meta"]).into();
    let result = send(port, token, Server::Network, params, body.clone()).await;
    let reads = params["name"] == "check_inbox" || params["name"] == "read_replies";
    let cursor = reads.then(|| read_cursor(&result)).flatten();
    let ack = cursor.map(|cursor| Ack {
        params: json!({"name": crate::chat::team::mailbox::ACK_TOOL, "arguments": {"cursor": cursor}}),
        body,
    });
    (result, ack)
}

/// Who calls the host's `agentCall` from this server: its session (learned from `params`' `_meta` or its agent's
/// files) and the outside app's token, when it has one. A call whose `_meta` names no session (a Tasks method of a
/// client that names it on `tools/call` only) is from the last session this process served, so its tasks stay its own.
async fn network_body(client: &str, params: &Value) -> Value {
    // This server's process, with a nonce so a reused pid never takes over another's session.
    static PROCESS: LazyLock<String> =
        LazyLock::new(|| format!("{}-{}", std::process::id(), &uuid::Uuid::new_v4().simple().to_string()[..8]));
    static LAST_SESSION: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let kind = codync_network::AgentKind::of_mcp_client(client);
    let meta = params.get("_meta").cloned().unwrap_or(Value::Null);
    // Claude Code's session is read from its registry: file work, off the async workers.
    let looked = tokio::task::spawn_blocking(move || {
        codync_network::sessions::session_id(kind, |k| std::env::var(k).ok(), &meta)
    });
    let session = {
        let found = looked.await.unwrap_or_default();
        let mut last = LAST_SESSION.locked();
        if found.is_some() {
            last.clone_from(&found);
        }
        found.or_else(|| last.clone())
    };
    let caller = crate::network::sessions::Caller {
        kind,
        session,
        process: PROCESS.clone(),
        cwd: std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    let mut body = json!({"agent": caller});
    if let Some(app) = APP_TOKEN.get() {
        body["mcpToken"] = app.as_str().into();
    }
    body
}

/// The `cursor` of a read's result, as `send` wrote it for the agent.
fn read_cursor(result: &Value) -> Option<String> {
    let text = result["content"][0]["text"].as_str()?;
    serde_json::from_str::<Value>(text).ok()?["cursor"].as_str().map(str::to_owned)
}

/// The network server's answer to an agent the host runs for a bot (`BOT_ENV` set): nothing.
fn refuse_bot(bot: Option<std::ffi::OsString>) -> Option<Value> {
    bot.map(|_| {
        let text = "You are a Codync bot: message others with your team tools (list_bots, message_bot).";
        json!({"content": [{"type": "text", "text": text}], "isError": true})
    })
}

/// Set in the environment of every agent the host runs for a bot (its id).
pub const BOT_ENV: &str = "CODYNC_BOT";

/// One tool call through the host. Failures are tool errors the agent can read, not protocol errors.
async fn call(port: u16, token: &str, bot: &str, params: &Value, server: Server) -> Value {
    send(port, token, server, params, json!({"botId": bot})).await
}

/// Posts a tool call (`body` says who calls) to the host's method for `server`.
async fn send(port: u16, token: &str, server: Server, params: &Value, mut body: Value) -> Value {
    body["name"] = params["name"].clone();
    // Fresh for each call (never the MCP request id, which each connection numbers on its own): an action it asks for
    // is found by it after a restart (`crate::actions`).
    body["callId"] = uuid::Uuid::new_v4().to_string().into();
    body["arguments"] = params.get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({}));
    let (method, timeout) = match server {
        Server::Connectors => ("connectorCall", Duration::from_secs(90)),
        Server::Routines => ("routineCall", Duration::from_secs(30)),
        Server::Workflows => ("workflowCall", crate::chat::own_action::APPROVAL_TIMEOUT + Duration::from_secs(30)),
        // A computer call may first wait for the computer lock.
        Server::Computer => ("computerCall", crate::screen::WAIT + Duration::from_mins(1)),
        // Starting a dev server may wait on an approval card, then for its port.
        Server::Chat if params["name"] == crate::dev_servers::START => {
            ("chatCall", crate::chat::own_action::APPROVAL_TIMEOUT + Duration::from_secs(25))
        }
        Server::Chat => ("chatCall", Duration::from_secs(if params["name"] == "send_file" { 70 } else { 30 })),
        Server::Team => ("teamCall", Duration::from_secs(30)),
        Server::Manage => ("manageCall", crate::chat::own_action::APPROVAL_TIMEOUT + Duration::from_secs(30)),
        Server::Memory => ("memoryCall", Duration::from_mins(2)),
        Server::Composio => ("composioCall", Duration::from_mins(2)),
        Server::RemoteWork => {
            let args = params.get("arguments").cloned().unwrap_or_default();
            (
                "remoteCall",
                crate::remote_work::home::timeout(params["name"].as_str().unwrap_or_default(), &args)
                    + Duration::from_secs(30),
            )
        }
        // A session may wait for its mail, or on a thread.
        Server::Network if params["name"] == "check_inbox" || params["name"] == "thread_wait" => {
            ("agentCall", WAIT_REPLY)
        }
        // Listing an agent's models starts it.
        Server::Network if params["name"] == "worker_capabilities" => ("agentCall", Duration::from_mins(2)),
        // The first listing may wait for the other computers.
        Server::Network => ("agentCall", Duration::from_secs(30)),
    };
    let res = host_call(port, token, method, &body, timeout).await;
    if broke_off(&res)
        && let Some(answer) = awaited(port, token, &body).await
    {
        return answer;
    }
    let unanswered = |why: &dyn std::fmt::Display| {
        let name = params["name"].as_str().unwrap_or_default();
        if !unanswered::reads(name) {
            unanswered::report(port, token, server);
        }
        unanswered::text(server, name, body["botId"].as_str().unwrap_or_default(), &why.to_string())
    };
    let error = match res {
        Ok(r) => {
            let ok = r.status().is_success();
            match r.json::<Value>().await {
                Ok(v) if ok => {
                    return match server {
                        Server::Computer | Server::RemoteWork if v["isError"] == true => {
                            json!({"content": v["content"], "isError": true})
                        }
                        Server::Computer | Server::RemoteWork => json!({"content": v["content"]}),
                        // A task (the Tasks extension) is the call's whole answer.
                        Server::Network if v["resultType"] == "task" => v,
                        Server::Chat
                        | Server::Team
                        | Server::Manage
                        | Server::Memory
                        | Server::Routines
                        | Server::Workflows
                        | Server::Network
                        | Server::Connectors => {
                            json!({"content": [{"type": "text", "text": v.to_string()}]})
                        }
                        Server::Composio => json!({"content": [{"type": "text", "text": v["result"].to_string()}]}),
                    };
                }
                Ok(v) => v["error"].as_str().unwrap_or("the Codync host refused the call").to_owned(),
                // The answer broke off: the call may have been done, and the host may have kept what it did.
                Err(e) if ok => match awaited(port, token, &body).await {
                    Some(answer) => return answer,
                    None => unanswered(&e),
                },
                Err(e) => format!("bad response from the Codync host: {e}"),
            }
        }
        // Never connected (`host_call` waited for a host that wasn't listening): nothing was done.
        Err(e) if e.is_connect() => format!("can't reach the Codync host: {e}"),
        Err(e) => unanswered(&e),
    };
    json!({"content": [{"type": "text", "text": error}], "isError": true})
}

/// Whether the call reached the host and its answer broke off (a host that restarted under it).
fn broke_off(res: &reqwest::Result<reqwest::Response>) -> bool {
    matches!(res, Err(e) if !e.is_connect())
}

/// How many more times an `awaitAction` whose own answer broke off asks again.
const AWAIT_AGAIN: usize = 3;

/// The answer of a call whose answer broke off, when it asked for one of Codync's own actions: the host keeps what
/// the action did (`awaitAction`, which waits for it to end). None when it asked for none, or the host can't tell.
async fn awaited(port: u16, token: &str, body: &Value) -> Option<Value> {
    let ask = json!({"botId": body.get("botId")?, "callId": body["callId"]});
    let wait = crate::chat::own_action::APPROVAL_TIMEOUT + Duration::from_secs(30);
    // A host that restarts again while this waits breaks this answer off too: ask again, a few times.
    let mut res = host_call(port, token, crate::actions::AWAIT, &ask, wait).await;
    for _ in 0..AWAIT_AGAIN {
        if !broke_off(&res) {
            break;
        }
        res = host_call(port, token, crate::actions::AWAIT, &ask, wait).await;
    }
    let res = res.ok()?;
    let ok = res.status().is_success();
    let answer: Value = res.json().await.ok()?;
    if ok {
        return Some(json!({"content": [{"type": "text", "text": answer.to_string()}]}));
    }
    // None made: what the call did can't be told here.
    let error = answer["error"].as_str().filter(|error| *error != crate::actions::NO_ACTION)?;
    Some(json!({"content": [{"type": "text", "text": error}], "isError": true}))
}

/// How long a call waits for the host to come back: an update restarts it while its agents keep working
/// (`agent::shim`).
const HOST_RESTART: Duration = Duration::from_mins(2);

/// One call to the host. A host that isn't listening is waited for: a call that never reached it can't have done
/// anything, so it goes again once the host is back.
pub(crate) async fn host_call(
    port: u16,
    token: &str,
    method: &str,
    body: &Value,
    timeout: Duration,
) -> reqwest::Result<reqwest::Response> {
    let gave_up = std::time::Instant::now() + HOST_RESTART;
    loop {
        let res = crate::http()
            .post(format!("http://127.0.0.1:{port}/api/{method}"))
            .bearer_auth(token)
            .json(body)
            .timeout(timeout)
            .send()
            .await;
        match res {
            Err(e) if e.is_connect() && std::time::Instant::now() < gave_up => {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            res => return res,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncReadExt;

    pub(crate) fn assert_tool_arrays_declare_items(server: &str, tools: &Value) {
        let Some(tools) = tools.as_array() else { panic!("{server}: tools must be an array") };
        assert!(!tools.is_empty(), "{server}: tools must not be empty");
        for tool in tools {
            let Some(name) = tool["name"].as_str() else { panic!("{server}: tool must have a name: {tool}") };
            let path = format!("{server}/{name}/inputSchema");
            let schema = &tool["inputSchema"];
            assert!(schema.is_object(), "{path} must be an object");
            assert_schema_arrays_declare_items(&path, schema);
        }
    }

    fn assert_schema_arrays_declare_items(path: &str, schema: &Value) {
        if schema.get("type").and_then(Value::as_str) == Some("array") {
            assert!(schema.get("items").is_some_and(Value::is_object), "{path} must declare an items object");
        }
        for keyword in ["properties", "patternProperties", "$defs", "definitions", "dependentSchemas"] {
            for (name, child) in schema.get(keyword).and_then(Value::as_object).into_iter().flatten() {
                assert_schema_arrays_declare_items(&format!("{path}/{keyword}/{name}"), child);
            }
        }
        for keyword in ["oneOf", "anyOf", "allOf", "prefixItems"] {
            for (index, child) in schema.get(keyword).and_then(Value::as_array).into_iter().flatten().enumerate() {
                assert_schema_arrays_declare_items(&format!("{path}/{keyword}/{index}"), child);
            }
        }
        for keyword in ["items", "additionalProperties", "contains", "propertyNames", "not", "if", "then", "else"] {
            if let Some(child) = schema.get(keyword).filter(|child| child.is_object()) {
                assert_schema_arrays_declare_items(&format!("{path}/{keyword}"), child);
            }
        }
    }

    #[test]
    fn built_in_tool_arrays_declare_items() {
        for (server, tools) in [
            ("workflows", crate::workflows::tool_list()),
            ("routines", crate::routines::tools()),
            ("chat", chat_tools()),
            ("manage", crate::chat::manage::tools()),
            ("team", crate::chat::team::tools()),
            ("network", crate::chat::team::assistant::tools()),
            ("memory", crate::chat::memory::tools()),
            ("connectors", crate::market::requests::tools()),
            ("composio", crate::market::composio::tools()),
        ] {
            assert_tool_arrays_declare_items(server, &tools);
        }
    }

    #[tokio::test]
    async fn a_call_waits_for_a_host_that_isnt_listening_yet() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let host = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 4096]).await;
            stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await.unwrap();
        });
        let res =
            host_call(port, "t", "x", &json!({}), Duration::from_secs(5)).await.expect("the call goes once it's back");
        assert!(res.status().is_success());
        host.await.unwrap();
    }

    #[tokio::test]
    async fn a_call_the_host_received_is_never_sent_again() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let received = Arc::new(AtomicUsize::new(0));
        let counted = received.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                // It read the call and went away without an answer.
                let _ = stream.read(&mut [0; 4096]).await;
            }
        });
        assert!(host_call(port, "t", "x", &json!({}), Duration::from_secs(5)).await.is_err());
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(received.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn every_chat_lists_one_set_of_tools_and_each_may_call_only_its_own() {
        use crate::chat::work::thread_may;
        let names: Vec<String> = chat_tools()
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect();
        // One list for every chat, a plan thread's too, so a session forked from another lists what that one does.
        for kept in ["request_decision", "send_file", "publish_artifact", "start_dev_server", "ask_chat", "save_plan"] {
            assert!(names.iter().any(|n| n == kept), "{kept} missing from {names:?}");
        }
        for gone in ["send_message", "react", "save_skill", "add_task", "set_name", "set_fallbacks"] {
            assert!(thread_may(ChatOf::Bot, gone), "the chat calls {gone}");
            assert!(!thread_may(ChatOf::Thread, gone), "a thread calls {gone}");
            assert!(!thread_may(ChatOf::Plan, gone), "a plan thread calls {gone}");
        }
        assert!(thread_may(ChatOf::Thread, "ask_chat"));
        assert!(!thread_may(ChatOf::Bot, "save_plan"), "a plan thread's tool, refused elsewhere");
        assert!(thread_may(ChatOf::Plan, "save_plan"));
        assert_eq!(ChatOf::of("groupchat-g.b"), ChatOf::Group);
        // A thread's side session acts for no box and doesn't talk as the thread itself (its reply there is its
        // answer).
        assert_eq!(ChatOf::of("groupchat-g.thread-1"), ChatOf::ThreadSide);
        for gone in ["add_task", "steer_task", "tell_thread", "send_message", "ask_chat", "work_status"] {
            assert!(!thread_may(ChatOf::ThreadSide, gone), "a thread's side session calls {gone}");
        }
        assert!(!thread_may(ChatOf::Group, crate::chat::work::plan::tools::OPEN));
    }

    #[test]
    fn a_reads_cursor_is_found_in_the_result_written_for_the_agent() {
        let read = json!({"cursor": "c1", "count": 1, "letters": "…", "you": "api-claude"});
        let written = json!({"content": [{"type": "text", "text": read.to_string()}]});
        assert_eq!(read_cursor(&written).as_deref(), Some("c1"));
        let none = json!({"content": [{"type": "text", "text": "No letters."}]});
        assert_eq!(read_cursor(&none), None);
    }

    #[test]
    fn the_network_server_refuses_a_bots_agent() {
        assert!(refuse_bot(Some("bot-1".into())).is_some_and(|v| v["isError"] == true));
        assert!(refuse_bot(None).is_none());
    }

    /// A host that read the call and went away without an answer.
    async fn host_that_hangs_up() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let _ = stream.read(&mut [0; 4096]).await;
            }
        });
        port
    }

    /// #1117: a call the host got but never answered may have been done. Saying the host can't be reached made bots
    /// send their message again, and the user got it twice.
    #[tokio::test]
    async fn a_call_the_host_got_but_never_answered_is_not_called_a_failure() {
        let port = host_that_hangs_up().await;
        let params = json!({"name": "send_message", "arguments": {"text": "Done."}});
        let answer = send(port, "t", Server::Chat, &params, json!({"botId": "b1"})).await;
        let text = answer["content"][0]["text"].as_str().unwrap_or_default();
        assert_eq!(answer["isError"], true, "{answer}");
        assert!(!text.contains("can't reach"), "the host got it: {text}");
        assert!(text.contains("search_history"), "it says how to check before sending again: {text}");
    }

    /// A call whose answer broke off after its headers still reads what the host kept (`awaitAction`), rather than
    /// saying it may or may not have been done.
    #[tokio::test]
    async fn a_call_whose_answer_breaks_off_mid_body_reads_the_kept_result() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let reply = if request.contains(crate::actions::AWAIT) {
                    let body = r#"{"bot":{"name":"Kept"}}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"bo".to_owned()
                };
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        let params = json!({"name": "update_bot", "arguments": {"botId": "dev", "name": "Kept"}});
        let answer = send(port, "t", Server::Manage, &params, json!({"botId": "lead"})).await;
        assert_ne!(answer["isError"], true, "{answer}");
        assert!(answer["content"][0]["text"].as_str().unwrap_or_default().contains("Kept"), "{answer}");
    }

    #[test]
    fn client_identity_reads_stateless_meta_and_starts_push_once() {
        let env = |k: &str| (k == "CLAUDE_CODE_MESSAGING_SOCKET").then(|| std::ffi::OsString::from("/tmp/claude.sock"));
        let expect_push = cfg!(unix);

        let mut stateless = ClientIdentity::default();
        assert_eq!(stateless.observe(Server::Network, "server/discover", &json!({}), env), (String::new(), false));
        let meta = json!({"_meta": {CLIENT_INFO: {"name": "claude-code", "version": "2.1.353"}}});
        assert_eq!(
            stateless.observe(Server::Network, "tools/call", &meta, env),
            ("claude-code".to_owned(), expect_push)
        );
        assert_eq!(
            stateless.observe(Server::Network, "tools/call", &json!({}), env),
            ("claude-code".to_owned(), false)
        );

        let mut on_discover = ClientIdentity::default();
        assert_eq!(
            on_discover.observe(Server::Network, "server/discover", &meta, env),
            ("claude-code".to_owned(), expect_push)
        );
        assert_eq!(
            on_discover.observe(Server::Network, "tasks/get", &json!({"taskId": "t1"}), env),
            ("claude-code".to_owned(), false)
        );

        let mut legacy = ClientIdentity::default();
        let init = json!({"protocolVersion": PROTOCOL_VERSION, "clientInfo": {"name": "claude-code"}});
        assert_eq!(legacy.observe(Server::Network, "initialize", &init, env), ("claude-code".to_owned(), expect_push));
        assert_eq!(legacy.observe(Server::Network, "tools/call", &json!({}), env), ("claude-code".to_owned(), false));

        let mut bare_meta = ClientIdentity::default();
        let bare = json!({"_meta": {CLIENT_INFO: {"name": "   "}, "clientInfo": {"name": "claude-code"}}});
        assert_eq!(
            bare_meta.observe(Server::Network, "tools/call", &bare, env),
            ("claude-code".to_owned(), expect_push)
        );
        // Once latched, a later conflicting name does not switch the stdio server's kind mid-session.
        let other = json!({"_meta": {CLIENT_INFO: {"name": "codex-mcp-client"}}});
        assert_eq!(bare_meta.observe(Server::Network, "tools/call", &other, env), ("claude-code".to_owned(), false));

        // On `initialize`, legacy `params.clientInfo.name` takes precedence over conflicting `_meta`.
        let mut init_precedence = ClientIdentity::default();
        let mixed = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "clientInfo": {"name": "claude-code"},
            "_meta": {CLIENT_INFO: {"name": "codex-mcp-client"}},
        });
        assert_eq!(
            init_precedence.observe(Server::Network, "initialize", &mixed, env),
            ("claude-code".to_owned(), expect_push)
        );
    }
}
