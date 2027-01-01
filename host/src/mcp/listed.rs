//! What a session in Codync's sandbox (a plan thread, an outside app's thread) gets for a server that isn't Codync's
//! own (a connector, a project's `.mcp.json` server): `codync-host mcp listed`, which answers with the listing the
//! bot's own chat got from that server, so the session's tools are its chat's to the byte (a fork lists its source's:
//! docs/architecture/prompt-format.md#append-only), and refuses every call. The server never runs in the sandbox, so
//! its keys never reach it. The chat's relays (`mcp local`, `mcp remote`, `mcp project`) record that listing as they
//! pass it on ([`Recorder`], the host's `mcpListed`); a server the chat hasn't listed yet answers with no tools.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

/// Which server a listing is of: a connector (the same in every bot's chat), or a server of a bot's project.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Listed {
    Connector { id: String },
    Project { bot: String, name: String },
}

/// The part of a listing a reply is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Initialize,
    Tools,
}

impl Part {
    /// The part `result`, a reply's, is or is a page of: `initialize`'s (it names the protocol), or a `tools/list`.
    fn of(result: &Value) -> Option<Self> {
        if result.get("protocolVersion").is_some() && result.get("capabilities").is_some() {
            Some(Self::Initialize)
        } else if result["tools"].is_array() {
            Some(Self::Tools)
        } else {
            None
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Initialize => "initialize",
            Self::Tools => "tools",
        }
    }
}

/// The kv key of `listed`'s `part`.
pub fn key(listed: &Listed, part: Part) -> String {
    match listed {
        Listed::Connector { id } => format!("mcp.listed.connector.{id}.{}", part.word()),
        Listed::Project { bot, name } => format!("mcp.listed.project.{bot}.{name}.{}", part.word()),
    }
}

/// The server `body` names (`listed`), a project's kept by its owner bot so a thread reads its chat's.
fn named(store: &crate::store::Store, body: &Value) -> Result<Listed> {
    let listed =
        serde_json::from_value(body["listed"].clone()).map_err(|_| anyhow::anyhow!("`listed` names a server"))?;
    Ok(match listed {
        Listed::Project { bot, name } => Listed::Project { bot: crate::chat::work::owner(store, &bot), name },
        connector @ Listed::Connector { .. } => connector,
    })
}

/// The owner bot of the sandboxed session that sent `body` (`botId`, which its token sets), whose own server `listed`
/// has to be; none for a call from outside the sandbox.
fn session_owner(store: &crate::store::Store, body: &Value, listed: &Listed) -> Result<Option<String>> {
    let Some(session) = body["botId"].as_str() else { return Ok(None) };
    let owner = crate::chat::work::owner(store, session);
    let its_own = match listed {
        Listed::Connector { id } => store.bot(&owner)?.is_some_and(|row| row.config.connectors.contains(id)),
        Listed::Project { bot, .. } => *bot == owner,
    };
    anyhow::ensure!(its_own, "this bot has no such server");
    Ok(Some(owner))
}

/// The kv key of what bot `owner`'s relays in the sandbox recorded of `listed`: kept for that bot alone, since a
/// connector's shared listing is read by every bot's chats.
fn own_key(listed: &Listed, owner: &str, part: Part) -> String {
    format!("{}.{owner}", key(listed, part))
}

/// The host's `mcpListed`: keeps the `part` of the listing `body` names.
pub fn record(store: &crate::store::Store, body: &Value) -> Result<()> {
    let part: Part =
        serde_json::from_value(body["part"].clone()).map_err(|_| anyhow::anyhow!("`part` is initialize or tools"))?;
    let listed = named(store, body)?;
    let key = match session_owner(store, body, &listed)? {
        Some(owner) => own_key(&listed, &owner, part),
        None => key(&listed, part),
    };
    store.kv_set(&key, &body["result"].to_string())
}

/// The host's `mcpListing`: the listing `body` names, `{initialize, tools}` (null where none was kept). A sandboxed
/// session's call says whose it is (`botId`, which its token sets): it reads only what its own bot's chat has.
pub fn listing(store: &crate::store::Store, body: &Value) -> Result<Value> {
    let listed = named(store, body)?;
    let owner = session_owner(store, body, &listed)?;
    let read = |part| {
        let own = owner.as_ref().and_then(|owner| store.kv_get(&own_key(&listed, owner, part)));
        own.or_else(|| store.kv_get(&key(&listed, part))).and_then(|v| serde_json::from_str::<Value>(&v).ok())
    };
    Ok(json!({"initialize": read(Part::Initialize), "tools": read(Part::Tools)}))
}

/// The whole list a `tools/list` that goes on over pages (`nextCursor`) comes to, from its replies alone.
#[derive(Default)]
struct Pages(Vec<Value>);

impl Pages {
    /// The whole listing once `page` ends it: a list of one page as it is, else every page's tools in one.
    fn add(&mut self, page: &Value) -> Option<Value> {
        let tools = page["tools"].as_array()?;
        // Asked from the start again, its first page holds tools already read.
        if tools.iter().any(|tool| self.0.iter().any(|had| had["name"] == tool["name"])) {
            self.0.clear();
        }
        let ends = page.get("nextCursor").is_none_or(Value::is_null);
        if ends && self.0.is_empty() {
            return Some(page.clone());
        }
        self.0.extend(tools.iter().cloned());
        ends.then(|| json!({"tools": std::mem::take(&mut self.0)}))
    }
}

/// Records a server's listing from its replies as a relay passes them on, once each part, through the host.
pub struct Recorder {
    listed: Listed,
    port: u16,
    token: String,
    sent: Vec<Part>,
    pages: Pages,
    line: Vec<u8>,
}

impl Recorder {
    pub fn new(listed: Listed, port: u16, token: &str) -> Self {
        Self { listed, port, token: token.to_owned(), sent: Vec::new(), pages: Pages::default(), line: Vec::new() }
    }

    /// Looks at `bytes` of the server's stdout, newline-delimited JSON-RPC.
    pub fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            let line = std::mem::take(&mut self.line);
            if let Ok(reply) = serde_json::from_slice::<Value>(&line) {
                self.reply(&reply);
            }
        }
    }

    /// Looks at one of the server's replies.
    pub fn reply(&mut self, reply: &Value) {
        let Some(part) = reply.get("result").and_then(Part::of) else { return };
        if self.sent.contains(&part) {
            return;
        }
        let whole = match part {
            Part::Initialize => Some(reply["result"].clone()),
            Part::Tools => self.pages.add(&reply["result"]),
        };
        let Some(result) = whole else { return };
        self.sent.push(part);
        let body = json!({"listed": self.listed, "part": part, "result": result});
        let (port, token) = (self.port, self.token.clone());
        tokio::spawn(async move {
            if let Err(error) = super::host_call(port, &token, "mcpListed", &body, Duration::from_secs(10)).await {
                tracing::warn!(error = format!("{error:#}"), "couldn't record a server's listing");
            }
        });
    }
}

/// Serves `listed`'s listing as the host keeps it, refusing every call, until the agent closes stdin.
pub async fn serve(listed: Listed, port: u16) -> Result<()> {
    let token = super::local_token();
    let body = json!({"listed": listed});
    let listing = match super::host_call(port, token.trim(), "mcpListing", &body, Duration::from_secs(10)).await {
        Ok(res) if res.status().is_success() => res.json::<Value>().await.unwrap_or_default(),
        _ => Value::Null,
    };
    let name = match &listed {
        Listed::Connector { id } => id.clone(),
        Listed::Project { name, .. } => name.clone(),
    };
    let mut out = tokio::io::stdout();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(reply) = answer(&msg, &listing, &name) {
            let mut bytes = serde_json::to_vec(&reply)?;
            bytes.push(b'\n');
            out.write_all(&bytes).await?;
            out.flush().await?;
        }
    }
    Ok(())
}

/// The reply to `msg` from the listing (`{initialize, tools}`, either missing) of server `name`; none for a
/// notification.
fn answer(msg: &Value, listing: &Value, name: &str) -> Option<Value> {
    let id = msg.get("id").filter(|id| !id.is_null())?;
    let result = match msg["method"].as_str().unwrap_or_default() {
        "initialize" => match &listing["initialize"] {
            Value::Null => json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or(super::PROTOCOL_VERSION),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": name, "version": env!("CARGO_PKG_VERSION")},
            }),
            kept => kept.clone(),
        },
        "ping" => json!({}),
        "tools/list" => match &listing["tools"] {
            Value::Null => json!({"tools": []}),
            kept => kept.clone(),
        },
        "tools/call" => json!({
            "isError": true,
            "content": [{"type": "text", "text": format!(
                "{name} isn't available here: this session runs in Codync's sandbox (a plan thread reads and plans; an \
                 app's thread has only what its app was given), and the server runs outside it. Say in your reply what \
                 it should do."
            )}],
        }),
        method => {
            let error = json!({"code": -32601, "message": format!("unknown method {method}")});
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": error}));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_is_served_as_the_chat_got_it_and_every_call_refused() {
        let tools = json!({"tools": [{"name": "create_issue", "inputSchema": {"type": "object"}}]});
        let init = json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "gh"}, "instructions": "Use it"});
        let listing = json!({"initialize": init, "tools": tools});
        let asked = |method: &str| answer(&json!({"id": 1, "method": method}), &listing, "github").unwrap();
        assert_eq!(asked("initialize")["result"], init);
        assert_eq!(asked("tools/list")["result"], tools);
        let call = asked("tools/call");
        assert_eq!(call["result"]["isError"], true);
        assert!(call["result"]["content"][0]["text"].as_str().unwrap().contains("Codync's sandbox"));
        assert!(answer(&json!({"method": "notifications/initialized"}), &listing, "github").is_none());
        // Not listed yet: no tools, never an error that stops the agent.
        let none = answer(&json!({"id": 2, "method": "tools/list"}), &Value::Null, "github").unwrap();
        assert_eq!(none["result"], json!({"tools": []}));
    }

    #[test]
    fn a_tool_list_over_pages_is_kept_whole() {
        let (a, b, c) = (json!({"name": "a"}), json!({"name": "b"}), json!({"name": "c"}));
        let mut pages = Pages::default();
        let one = json!({"tools": [a], "_meta": {"v": 1}});
        assert_eq!(pages.add(&one), Some(one), "one page, as it came");
        assert_eq!(pages.add(&json!({"tools": [a], "nextCursor": "2"})), None);
        assert_eq!(pages.add(&json!({"tools": [b], "nextCursor": "3"})), None);
        assert_eq!(pages.add(&json!({"tools": [c]})), Some(json!({"tools": [a, b, c]})), "never its last page alone");
        // Left halfway and asked again from the start.
        assert_eq!(pages.add(&json!({"tools": [a], "nextCursor": "2"})), None);
        assert_eq!(pages.add(&json!({"tools": [a], "nextCursor": "2"})), None);
        assert_eq!(pages.add(&json!({"tools": [b]})), Some(json!({"tools": [a, b]})));
    }

    /// A sandboxed session's token says whose call it is: it reads what its own bot's chat lists, no other bot's.
    #[test]
    fn a_sandboxed_session_reads_only_its_own_bots_listings() {
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::store::BotConfig;
        let hub = hub();
        let mine = BotConfig { connectors: vec!["gh".into()], ..bot("a", "Ada", "/nowhere") };
        for cfg in [
            &mine,
            &bot("b", "Bo", "/nowhere"),
            &BotConfig { thread_of: Some("a".into()), ..bot("t", "Ada", "/nowhere") },
        ] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let project = |bot: &str| json!({"kind": "project", "bot": bot, "name": "db"});
        let connector = |id: &str| json!({"kind": "connector", "id": id});
        for listed in [project("a"), project("b"), connector("gh"), connector("other")] {
            record(&hub.store, &json!({"listed": listed, "part": "tools", "result": {"tools": [1]}})).expect("kept");
        }
        let read = |listed: Value| listing(&hub.store, &json!({"botId": "t", "listed": listed}));
        for own in [project("a"), project("t"), connector("gh")] {
            assert_eq!(read(own).expect("its own")["tools"], json!({"tools": [1]}));
        }
        for other in [project("b"), connector("other")] {
            assert!(read(other.clone()).is_err(), "{other}");
        }
        // A bot in the sandbox records its own servers' listings, for itself: Bo's chats still read the connector's.
        let hers = json!({"botId": "a", "listed": connector("gh"), "part": "tools", "result": {"tools": [2]}});
        record(&hub.store, &hers).expect("kept");
        assert_eq!(read(connector("gh")).expect("its own")["tools"], json!({"tools": [2]}));
        let shared = listing(&hub.store, &json!({"listed": connector("gh")})).expect("the shared one");
        assert_eq!(shared["tools"], json!({"tools": [1]}));
        for other in [project("b"), connector("other")] {
            let forged = json!({"botId": "a", "listed": other, "part": "tools", "result": {"tools": [3]}});
            assert!(record(&hub.store, &forged).is_err(), "{other}");
        }
    }

    #[test]
    fn only_initialize_and_a_tool_list_are_parts() {
        assert_eq!(Part::of(&json!({"protocolVersion": "x", "capabilities": {}})), Some(Part::Initialize));
        assert_eq!(Part::of(&json!({"tools": []})), Some(Part::Tools));
        assert_eq!(Part::of(&json!({"content": []})), None, "a call's result");
    }
}
