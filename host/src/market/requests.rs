//! Durable, non-secret connection requests. Only the client submits credentials;
//! tools receive status, never credential values.

mod app;
mod over;

pub use over::{Check, connected};

use super::{composio::is_entry, connectors};
use crate::analytics::{self, Event};
use crate::chat::{prompt::TOLD, work};
use crate::prompt::NoteKind;
use crate::{
    agent::bot::{Cmd, Refresh},
    hub::Hub,
    store::{BotConfig, Entry, EntryKind, Lane, now_ms},
};
use anyhow::{Result, anyhow, bail, ensure};
use over::Why;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

// interface-text-ok: the agent reads it
pub const INSTRUCTIONS: &str = "Connect external services with search_connectors, list_connectors and request_connection. To update an installed connector's key use request_secret. To sign in to a website or app on the screen, check list_logins, ask with request_login if it's missing, then type it with the computer tool type_login. Requests appear as secure cards in the user's conversation. Never ask for passwords or keys in ordinary chat or tool arguments. After requesting, finish your turn and wait; Codync resumes you after the user completes setup. When the user would rather not, or you go on without it, take the request back with cancel_request.";
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum RequestKind {
    Connection,
    Secret,
    App,
    Login,
    /// The bot's own agent (Claude Code…) needs signing in; posted by the host, not a tool.
    Agent,
    /// The bot's agent (Cursor) refused a folder it doesn't trust: may it trust it? Posted by the host, answered with
    /// `answerFolderTrust` (`folder_trust`), never through `finishConnectionRequest`.
    FolderTrust,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum RequestStatus {
    Pending,
    Ready,
    Cancelled,
    /// A password, login or connector request nobody answered in [`MAX_AGE`].
    Expired,
    /// The user said Not now to a folder trust card (`folder_trust`).
    Declined,
}

fn has_status(request: &Value, status: RequestStatus) -> bool {
    serde_json::from_value::<RequestStatus>(request["status"].clone()).ok() == Some(status)
}

pub(super) const MAX_AGE: i64 = 24 * 60 * 60 * 1000;
static MUTATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// interface-text-ok: what the agent's tools say of themselves
pub fn tools() -> Value {
    json!([
        {"name":"search_connectors","description":"Find registry connectors by service name.","inputSchema":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}},
        {"name":"list_connectors","description":"List installed connectors without credentials. `health` is null while nothing went wrong with one.","inputSchema":{"type":"object","properties":{}}},
        {"name":"request_connection","description":"Invite the user to install or authorize a connector. Supply either registryName from search or connectorId from the installed list.","inputSchema":{"type":"object","properties":{"registryName":{"type":"string"},"connectorId":{"type":"string"},"reason":{"type":"string"}},"required":["reason"]}},
        {"name":"request_app","description":"Get a hosted app connected through Composio, for example gmail or slack: posts a card if the user has something to do first. With the Composio connector on, use its own tools instead.","inputSchema":{"type":"object","properties":{"toolkit":{"type":"string"},"reason":{"type":"string"}},"required":["toolkit","reason"]}},
        {"name":"list_logins","description":"List saved website and app logins (site and username; never passwords).","inputSchema":{"type":"object","properties":{}}},
        {"name":"request_login","description":"Ask the user to save a login for a website or app, e.g. github.com. They fill it in on a secure card; you never see the password. Then use the computer tool type_login.","inputSchema":{"type":"object","properties":{"site":{"type":"string","description":"The website's domain, or the app's name."},"reason":{"type":"string"}},"required":["site","reason"]}},
        {"name":"request_secret","description":"Ask the user to securely provide a credential for an installed connector. The value goes directly to that connector and is never returned to you.","inputSchema":{"type":"object","properties":{"connectorId":{"type":"string"},"field":{"type":"string"},"location":{"type":"string","enum":["env","header"]},"reason":{"type":"string"}},"required":["connectorId","field","location","reason"]}},
        {"name":"cancel_request","description":"Take back a request of yours that still waits for the user: they said no, or you no longer need it. Its card closes.","inputSchema":{"type":"object","properties":{"requestId":{"type":"string"}},"required":["requestId"]}}
    ])
}

/// What a request `card` asks, and whether those are Codync's own words (its agent's sign-in, a folder to trust)
/// rather than the reason its bot gave. None for an entry that is no request card.
pub fn asks(card: &Entry) -> Option<(String, bool)> {
    let request = &card.data["connectionRequest"];
    if request.is_null() {
        return None;
    }
    let kind = serde_json::from_value::<RequestKind>(request["kind"].clone()).ok();
    let ours = matches!(kind, Some(RequestKind::Agent | RequestKind::FolderTrust));
    Some((card.data["text"].as_str().unwrap_or_default().to_owned(), ours))
}

pub async fn call(hub: &Arc<Hub>, bot: &str, name: &str, args: &Value) -> Result<Value> {
    hub.store.bot(bot)?.filter(|b| !b.deleted && !b.config.is_group()).ok_or_else(|| anyhow!("unknown bot"))?;
    // A card a group chat raises in its room is its bot's: the bot's connectors change, and the room shows who.
    let asker = work::chat_owner(hub, bot);
    match name {
        "search_connectors" => super::browse_connectors(&hub.store, text(args, "query")?, "").await,
        "list_connectors" => super::list_connectors(&hub.store),
        "list_logins" => super::logins::list(&hub.store),
        "request_login" => {
            let site = super::logins::normalize_site(text(args, "site")?);
            if site.is_empty() || site.len() > 200 {
                bail!("give the website's domain or the app's name");
            }
            post(hub, bot, &asker, args, json!({"kind":RequestKind::Login,"title":site,"site":site}))
        }
        "request_app" => app::request(hub, bot, &asker, args).await,
        "cancel_request" => over::take_back(hub, &asker, args),
        "request_connection" | "request_secret" => {
            let installed = args["connectorId"].as_str().filter(|s| !s.is_empty());
            let (title, registry) = if let Some(id) = installed {
                let c = connectors(&hub.store)?
                    .into_iter()
                    .find(|c| c.id == id)
                    .ok_or_else(|| anyhow!("unknown connector"))?;
                (c.name, c.registry_name)
            } else {
                let registry = text(args, "registryName")?;
                let item = super::connector_info(&hub.store, registry).await?;
                (item["title"].as_str().unwrap_or(registry).to_owned(), Some(registry.to_owned()))
            };
            let secret = name == "request_secret";
            if secret {
                if installed.is_none() {
                    bail!("a secret request needs an installed connector");
                }
                let field = text(args, "field")?;
                if field.len() > 128 || !field.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                    bail!("invalid credential field");
                }
                if !matches!(text(args, "location")?, "env" | "header") {
                    bail!("invalid credential destination");
                }
            }
            let request = json!({"kind":if secret {RequestKind::Secret} else {RequestKind::Connection}, "title":title,
                "registryName":registry, "connectorId":installed,
                "field":if secret {args["field"].clone()} else {Value::Null},
                "location":if secret {args["location"].clone()} else {Value::Null}});
            post(hub, bot, &asker, args, request)
        }
        _ => bail!("unknown connection tool"),
    }
}

/// Posts what the bot `asker` asks of the user (`request`) as a waiting card in the chat `bot` works in, under the
/// bot's own `reason` in `args`.
fn post(hub: &Hub, bot: &str, asker: &str, args: &Value, mut request: Value) -> Result<Value> {
    let lane = hub.runtime(bot).lane.unwrap_or_else(|| Lane::main(bot));
    let reason: String = text(args, "reason")?.chars().take(400).collect();
    request["botId"] = asker.into();
    request["status"] = serde_json::to_value(RequestStatus::Pending)?;
    let data = json!({"text":reason,"connectionRequest":request});
    let entry = hub
        .add_entry(&lane, EntryKind::Notice, hub.store.max_turn(asker), &data)
        .ok_or_else(|| anyhow!("could not save the request"))?;
    over::asked_again(hub, &entry)?;
    Ok(json!({"requestId":entry.id,"status":"waitingForUser"}))
}

/// Ends the password, login and connector requests older than [`MAX_AGE`] or that nobody waits for any more, now and
/// every ten minutes, so none keeps its bot's dot for good.
pub fn watch_age(hub: &Arc<Hub>) {
    let hub = Arc::clone(hub);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_mins(10));
        loop {
            tick.tick().await;
            if let Err(error) = expire_old(&hub, now_ms()).await {
                tracing::warn!(error = format!("{error:#}"), "couldn't expire old requests");
            }
        }
    });
}

async fn expire_old(hub: &Hub, now: i64) -> Result<()> {
    let _guard = MUTATION.lock().await;
    for card in hub.store.requests_waiting_since_before(i64::MAX)? {
        if card.created_at < now - MAX_AGE {
            close(hub, &card, Why::Age)?;
        } else if over::abandoned(&hub.store, &card)? {
            close(hub, &card, Why::AskerGone)?;
        }
    }
    Ok(())
}

/// Whether `request` is for connector `id`. One to install it names no connector until it is done, only the registry's
/// entry: `installs_it` says whether that entry is the connector's.
fn is_for(request: &Value, id: &str, installs_it: impl Fn(&str) -> bool) -> bool {
    match request["connectorId"].as_str() {
        Some(connector) => connector == id,
        None => request["registryName"].as_str().is_some_and(installs_it),
    }
}

/// The connector `id` (the registry's `registry`) was removed: the requests that wait for it are cancelled (#1114).
/// The cards for its key or sign-in can't be completed any more; those to install it or connect its app could, but
/// the user just took it away, so they don't keep the bot waiting on them. A bot that still needs it asks again.
pub fn connector_removed(hub: &Hub, id: &str, registry: Option<&str>) -> Result<()> {
    for card in hub.store.requests_waiting_since_before(i64::MAX)? {
        if is_for(&card.data["connectionRequest"], id, |entry| registry == Some(entry)) {
            close(hub, &card, Why::ConnectorRemoved)?;
        }
    }
    Ok(())
}

/// Ends request `card`, which nobody will answer, for `why`.
fn close(hub: &Hub, card: &Entry, why: Why) -> Result<()> {
    let status = if why == Why::Age { RequestStatus::Expired } else { RequestStatus::Cancelled };
    if end(hub, &card.id, status)? {
        let kind = card.data["connectionRequest"]["kind"].clone();
        let mut properties = serde_json::Map::from_iter([("kind".to_owned(), kind), ("reason".to_owned(), json!(why))]);
        if why == Why::Age {
            properties.insert("connected".to_owned(), over::missed(&hub.store, card)?.into());
        }
        analytics::capture(hub, Event::ConnectionRequestExpired, properties);
    }
    Ok(())
}

/// Ends request card `id` as `status` if it still waits: whether it did. Read again under the emission lock: a rewind or
/// answer since the caller read it leaves it as it is.
pub(super) fn end(hub: &Hub, id: &str, status: RequestStatus) -> Result<bool> {
    let mut ended = false;
    hub.edit_entry(id, |e| {
        if e.data["removed"] == true || !has_status(&e.data["connectionRequest"], RequestStatus::Pending) {
            return Ok(false);
        }
        e.data["connectionRequest"]["status"] = serde_json::to_value(status)?;
        ended = true;
        Ok(true)
    })?;
    Ok(ended)
}

/// The messages request `card` holds: they couldn't be answered, and go out again.
pub fn held(card: &Entry) -> impl Iterator<Item = &str> {
    card.data["connectionRequest"]["entryIds"].as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// Adds `messages` to those the request card of `data` holds, each once: whether one was new.
pub(super) fn hold(data: &mut Value, messages: &[String]) -> bool {
    let mut ids = data["connectionRequest"]["entryIds"].as_array().cloned().unwrap_or_default();
    let before = ids.len();
    for id in messages {
        if !ids.iter().any(|v| v == id.as_str()) {
            ids.push(json!(id));
        }
    }
    let joined = ids.len() > before;
    if joined {
        data["connectionRequest"]["entryIds"] = Value::Array(ids);
    }
    joined
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| anyhow!("{key} is required"))
}

/// Request card `id`, when it still waits for an answer.
fn waiting(hub: &Hub, id: &str) -> Result<Entry> {
    let e = hub.store.entry(id).ok_or_else(|| anyhow!("unknown connection request"))?;
    ensure_waiting(&e)?;
    Ok(e)
}

fn ensure_waiting(card: &Entry) -> Result<()> {
    ensure!(
        has_status(&card.data["connectionRequest"], RequestStatus::Pending),
        "This request is already completed or cancelled."
    );
    Ok(())
}

fn pending(hub: &Hub, id: &str, cancelling: bool) -> Result<Entry> {
    let e = waiting(hub, id)?;
    // An agent sign-in card doesn't expire; each message it holds does (`agent_sign_in`).
    let agent = serde_json::from_value(e.data["connectionRequest"]["kind"].clone()).ok() == Some(RequestKind::Agent);
    if !cancelling && !agent && now_ms() - e.created_at > MAX_AGE {
        bail!("This request expired. Ask the bot for a new request.");
    }
    let bot = text(&e.data["connectionRequest"], "botId")?;
    hub.store.bot(bot)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("The bot that asked was removed."))?;
    Ok(e)
}

pub async fn finish(hub: &Arc<Hub>, args: &Value) -> Result<Value> {
    let _guard = MUTATION.lock().await;
    let id = text(args, "entryId")?;
    if let Some(entry) = hub.store.entry(id)
        && has_status(&entry.data["connectionRequest"], RequestStatus::Ready)
    {
        return Ok(json!({"entry":entry}));
    }
    let e = pending(hub, id, args["cancel"] == true)?;
    let request = &e.data["connectionRequest"];
    let kind: RequestKind = serde_json::from_value(request["kind"].clone())?;
    // An older app shows a folder trust card as a connector's, with a Connect button that lands here.
    ensure!(kind != RequestKind::FolderTrust, "Update the app to answer this card: Trust or Not now.");
    if args["cancel"] == true {
        let mut data = e.data.clone();
        data["connectionRequest"]["status"] = serde_json::to_value(RequestStatus::Cancelled)?;
        return Ok(json!({"entry":hub.set_entry(id, &data).ok_or_else(|| anyhow!("could not cancel request"))?}));
    }
    if kind == RequestKind::Agent {
        let backend = text(request, "backend")?;
        if !super::agent_sign_in::confirm(hub, backend, request["loginProfile"].as_str()).await? {
            bail!("{} isn't signed in yet.", text(request, "title")?);
        }
        return Ok(json!({"entry": hub.store.entry(id)}));
    }
    if kind == RequestKind::Login {
        let login = super::logins::save(
            &hub.store,
            text(request, "site")?,
            args["username"].as_str().unwrap_or_default(),
            text(args, "value")?,
        )?;
        let (site, saved, username) = (&login.site, &login.id, &login.username);
        let note = if username.is_empty() {
            format!(
                "Login for {site} saved as `{saved}`. Type it with the computer tool type_login; the password is never shown to you. Continue your work."
            )
        } else {
            format!(
                "Login for {site} (username {username}) saved as `{saved}`. Type it with the computer tool type_login; the password is never shown to you. Continue your work."
            )
        };
        return complete(hub, &e, NoteKind::Login, &note);
    }
    let connector_id = request["connectorId"]
        .as_str()
        .or(args["connectorId"].as_str())
        .ok_or_else(|| anyhow!("choose a connector"))?;
    if kind == RequestKind::App {
        // By the app the card names: a connector can have its id (`composio::toolkit_of`).
        super::verify::app(&hub.store, text(request, "toolkit")?).await?;
    } else {
        super::update_connectors(&hub.store, |all| {
            let c = all.iter_mut().find(|c| c.id == connector_id).ok_or_else(|| anyhow!("unknown connector"))?;
            ensure!(is_for(request, &c.id, |entry| is_entry(c, entry)), "this connector does not match the request");
            if kind == RequestKind::Secret {
                let value = text(args, "value")?;
                if value.len() > super::MAX_CREDENTIAL_BYTES {
                    bail!("A credential field is too large.");
                }
                let field = text(request, "field")?.to_owned();
                match text(request, "location")? {
                    "env" if c.command.is_some() => {
                        c.env.insert(field, value.to_owned());
                    }
                    "header" if c.url.is_some() => {
                        c.headers.insert(field, value.to_owned());
                    }
                    _ => bail!("credential destination does not match this connector"),
                }
            }
            Ok(())
        })?;
        super::verify::verify(&hub.store, connector_id, hub.port).await?;
        // The other bots that wait for it go on too, once this answer is through (it holds MUTATION).
        connected(hub, connector_id, Check::Passed);
    }
    // The check can take a while, and removing the connector meanwhile cancels the request (`connector_removed`).
    waiting(hub, id)?;
    finish_with(hub, &e, connector_id)
}

/// Request `e`'s connector `connector_id` works: it is on for the bot that asked from now on, which goes on with it.
fn finish_with(hub: &Arc<Hub>, e: &Entry, connector_id: &str) -> Result<Value> {
    let request = &e.data["connectionRequest"];
    let bot = text(request, "botId")?;
    // A thread's sessions get its bot's connectors (`Actor::home`), never its own row's.
    let owner = work::owner(&hub.store, bot);
    let row = hub.store.bot(&owner)?.ok_or_else(|| anyhow!("unknown bot"))?;
    let mut enabled = row.config.connectors;
    if !enabled.iter().any(|s| s == connector_id) {
        enabled.push(connector_id.to_owned());
    }
    hub.update_bot(&json!({"id":owner,"connectors":enabled}))?;
    // A thread's actor stopped as its work ended: it starts again to open its session with the tools.
    let woke = owner != bot && work::wake(hub, bot)?;
    hub.send_cmd(bot, Cmd::RefreshTools(Refresh::Asked))?;
    let note = set_up(request["title"].as_str().unwrap_or_default());
    let done = complete(hub, e, NoteKind::Connection, &note);
    if woke {
        // It has work again, unless the request was cancelled meanwhile.
        work::rest(hub, &owner, bot);
    }
    done
}

/// What a chat goes on with once the connection `name` is set up.
fn set_up(name: &str) -> String {
    format!(
        "Connection setup completed: {name}. Credentials were submitted securely and are not in this conversation. Continue your work."
    )
}

/// Marks request `e` ready and resumes its bot once with `note`, unless the request was cancelled meanwhile.
fn complete(hub: &Arc<Hub>, e: &Entry, kind: NoteKind, note: &str) -> Result<Value> {
    let bot = text(&e.data["connectionRequest"], "botId")?.to_owned();
    let entry = hub.edit_entry(&e.id, |card| {
        ensure_waiting(card)?;
        card.data["connectionRequest"]["status"] = serde_json::to_value(RequestStatus::Ready)?;
        Ok(true)
    })?;
    let thread = hub.store.bot(&bot)?.map(|row| row.config).filter(BotConfig::in_box);
    if let Some(thread) = thread {
        work::resume(hub, &thread, &ack_id(&e.id), message(kind, note))?;
    } else if let Some(go_on) = go_on(hub, &ack_id(&e.id), Lane::main(&e.bot_id), kind, note)? {
        hub.send_cmd(&resumed(hub, e, &bot)?, go_on)?;
    }
    Ok(json!({"entry":entry}))
}

/// The message that resumes a chat after `what` it waited for.
fn ack_id(what: &str) -> String {
    format!("connection-ack-{what}")
}

/// Adds `note` to `lane` as message `id` and gives the command that resumes a chat with it; none when it was added
/// before.
fn go_on(hub: &Hub, id: &str, lane: Lane, kind: NoteKind, note: &str) -> Result<Option<Cmd>> {
    let data = message(kind, note);
    let text = data[TOLD].as_str().unwrap_or_default().to_owned();
    let (ack, added) = hub.add_entry_once(id, &lane, EntryKind::User, 0, &data)?;
    Ok(added.then_some(Cmd::Send { lane, entry_id: ack.id, text }))
}

/// `note` as the message a chat goes on with. The chat shows it as written; the bot reads it as a `<codync_note>` of
/// `kind` (a site, a username and a connector's title are outside words).
fn message(kind: NoteKind, note: &str) -> Value {
    let told = kind.element().data(note).to_string();
    // Written for the user, not by them: memory doesn't take it as their words, and the apps show Codync's own
    // sentence (`ours`) in their language. A resend reads `told`.
    json!({"text": note, (TOLD): told, "status": "queued", "from": "host", "ours": true})
}

/// Who goes on after `bot`'s request `e`: the bot, or for a card in a group its group chat there, which asked, set
/// up as the bot is now (`chat::group::chats`).
fn resumed(hub: &Arc<Hub>, e: &Entry, bot: &str) -> Result<String> {
    if !hub.store.bot(&e.bot_id)?.is_some_and(|row| row.config.is_group()) {
        return Ok(bot.to_owned());
    }
    let member = hub.store.bot(bot)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    let group = hub.store.bot(&e.bot_id)?.map(|row| row.config.members).unwrap_or_default();
    if !group.iter().any(|m| m == bot) {
        bail!("The bot that asked left the group.");
    }
    crate::chat::group::chats::sync(hub, &e.bot_id, &member)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::store::Store;
    use std::path::{Path, PathBuf};

    pub(in crate::market) fn fixture() -> (Arc<Hub>, PathBuf) {
        let (hub, dir) = unstarted();
        hub.start().unwrap();
        (hub, dir)
    }

    /// [`fixture`] before its workers run: one of them takes the analytics a test wants to read.
    pub(super) fn unstarted() -> (Arc<Hub>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-credentials-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        let cfg: BotConfig = serde_json::from_value(json!({"id":"bot","name":"bot","backend":"fixture","cwd":dir,"command":codync_agent::shell::python(&agent),"notify":false})).unwrap();
        store.save_bot(&cfg).unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let c: super::super::Connector = serde_json::from_value(json!({"id":"fixture","name":"Fixture","command":python,"args":[PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/credential_mcp.py")]})).unwrap();
        super::super::save_connectors(&store, &[c]).unwrap();
        let hub = Hub::new(
            store,
            "test".into(),
            crate::remote::identity::Identity::load_or_create(&dir).unwrap(),
            "test".into(),
            19222,
        );
        (hub, dir)
    }

    #[tokio::test]
    async fn secure_submission_enables_connector_and_resumes_only_once() {
        let (hub, dir) = fixture();
        let r = call(
            &hub,
            "bot",
            "request_secret",
            &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Connect the test service"}),
        )
        .await
        .unwrap();
        let id = r["requestId"].as_str().unwrap();
        let submitted = json!({"entryId":id,"value":"test-private-key"});
        let first = finish(&hub, &submitted).await.unwrap();
        assert_eq!(first["entry"]["data"]["connectionRequest"]["status"], "ready");
        assert!(!first.to_string().contains("test-private-key"));
        assert!(hub.store.bot("bot").unwrap().unwrap().config.connectors.contains(&"fixture".to_owned()));
        assert!(!hub.store.kv_read("connectors").unwrap().unwrap().contains("test-private-key"));
        finish(&hub, &submitted).await.unwrap();
        let history = hub.store.history("bot", i64::MAX, 100).unwrap();
        assert_eq!(history.iter().filter(|e| e.id == format!("connection-ack-{id}")).count(), 1);
        assert!(!serde_json::to_string(&history).unwrap().contains("test-private-key"));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A request a member makes from its group chat in a group is the member's, in the room.
    #[tokio::test]
    async fn a_request_from_a_group_chat_is_its_bots_in_the_room() {
        let (hub, dir) = fixture();
        let group = hub
            .create_bot(
                serde_json::from_value(json!({"id":"","kind":"group","name":"Crew","members":["bot"]})).unwrap(),
            )
            .unwrap();
        let group = group["id"].as_str().unwrap().to_owned();
        let member = hub.store.bot("bot").unwrap().unwrap().config;
        let thread = crate::chat::group::chats::sync(&hub, &group, &member).unwrap();
        hub.set_runtime(&thread, |r| r.lane = Some(Lane::main(&group)));
        let r = call(
            &hub,
            &thread,
            "request_secret",
            &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Connect the test service"}),
        )
        .await
        .unwrap();
        let id = r["requestId"].as_str().unwrap();
        let card = hub.store.entry(id).unwrap();
        assert_eq!((card.bot_id.as_str(), &card.data["connectionRequest"]["botId"]), (group.as_str(), &json!("bot")));
        finish(&hub, &json!({"entryId":id,"value":"test-private-key"})).await.unwrap();
        assert!(hub.store.bot("bot").unwrap().unwrap().config.connectors.contains(&"fixture".to_owned()));
        let synced = hub.store.bot(&thread).unwrap().unwrap().config;
        assert!(synced.connectors.contains(&"fixture".to_owned()), "its group chat goes on with the connector");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Composio connects apps through its own connector, so the card asks for that one: a card for the app itself
    /// could never be completed (#1907).
    #[tokio::test]
    async fn a_request_for_an_app_is_completed_once_composio_is_connected() {
        let (hub, dir) = fixture();
        super::super::update_connectors(&hub.store, |all| {
            all[0].registry_name = Some("io.github.ComposioHQ/composio".into());
            all[0].env.insert("API_KEY".into(), "test-private-key".into());
            Ok(())
        })
        .unwrap();
        let args = json!({"toolkit":"gmail","reason":"Connect Gmail to send the report"});
        let asked = call(&hub, "bot", "request_app", &args).await.unwrap();
        let done = finish(&hub, &json!({"entryId":asked["requestId"]})).await.expect("the card can be completed");
        assert_eq!(done["entry"]["data"]["connectionRequest"]["status"], "ready");
        let asked = call(&hub, "bot", "request_app", &args).await.unwrap();
        assert_eq!(
            (&asked["status"], &asked["connectorId"]),
            (&json!("ready"), &json!("fixture")),
            "on for the bot now"
        );
        assert_eq!(hub.store.badge("bot", i64::MAX).waiting, 0, "no card is left to wait for");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remote_control_devices_cannot_retrieve_credentials_or_forge_requests() {
        let caller =
            crate::api::devices::Caller::Device { key: "test".into(), scopes: vec![crate::store::Scope::Control] };
        for method in ["connectorRuntime", "connectorTarget", "connectorCall", "updateConnector"] {
            assert!(crate::api::devices::permit(&caller, method).is_err());
        }
        assert!(crate::api::devices::permit(&caller, "connectorRequestFinish").is_ok());
    }

    #[tokio::test]
    async fn a_request_nobody_answers_expires_after_a_day() {
        let (hub, dir) = fixture();
        let r = call(&hub, "bot", "request_login", &json!({"site":"github.com","reason":"Sign in"})).await.unwrap();
        let id = r["requestId"].as_str().unwrap();
        expire_old(&hub, now_ms()).await.unwrap();
        assert_eq!(hub.store.badge("bot", i64::MAX).waiting, 1, "still within its day");
        expire_old(&hub, now_ms() + MAX_AGE + 1000).await.unwrap();
        let card = hub.store.entry(id).unwrap();
        assert_eq!(card.data["connectionRequest"]["status"], "expired");
        assert_eq!(hub.store.badge("bot", i64::MAX).waiting, 0);
        // One a rewind took back no longer waits: it isn't expired, or counted, a day later.
        let r = call(&hub, "bot", "request_login", &json!({"site":"gitlab.com","reason":"Sign in"})).await.unwrap();
        let taken = hub.store.entry(r["requestId"].as_str().unwrap()).unwrap();
        hub.rewind_entries("bot", taken.seq, taken.turn).unwrap();
        expire_old(&hub, now_ms() + MAX_AGE + 1000).await.unwrap();
        assert_eq!(hub.store.entry(&taken.id).unwrap().data["connectionRequest"]["status"], "pending");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The user needn't come back to the card (#1900): the app that waited for their sign-in may be gone by then.
    #[tokio::test]
    async fn a_request_completes_once_its_connector_was_set_up_elsewhere() {
        let (hub, dir) = fixture();
        super::super::update_connectors(&hub.store, |all| {
            all[0].env.insert("API_KEY".into(), "test-private-key".into());
            Ok(())
        })
        .unwrap();
        let on = json!({"id":"bot","connectors":["fixture"]});
        let off = json!({"id":"bot","connectors":[]});
        for (from, before, method, args) in [
            ("Extensions, on for the bot", &on, "connectorVerify", json!({"id":"fixture"})),
            ("the bot's settings, where it was off", &off, "updateBot", on.clone()),
        ] {
            hub.update_bot(before).unwrap();
            let asked = json!({"connectorId":"fixture","reason":"Connect the test service"});
            let asked = call(&hub, "bot", "request_connection", &asked).await.unwrap();
            crate::api::dispatch(&hub, &crate::api::devices::Caller::Local, method, args).await.unwrap();
            completes(&hub, asked["requestId"].as_str().unwrap(), from).await;
        }
        assert_eq!(hub.store.badge("bot", i64::MAX).waiting, 0);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Request card `id` completes without an answer on it, its connector set up `from` elsewhere.
    async fn completes(hub: &Hub, id: &str, from: &str) {
        let status = || hub.store.entry(id).unwrap().data["connectionRequest"]["status"].clone();
        let waited = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            while status() != "ready" {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        });
        assert!(waited.await.is_ok(), "set up in {from}, its card reads {}", status());
        assert!(hub.store.entry(&format!("connection-ack-{id}")).is_some(), "the bot goes on");
    }

    /// One answer does for every bot that waits for the connector: here the key the first one asked for.
    #[tokio::test]
    async fn answering_one_bots_card_completes_another_bots_for_the_same_connector() {
        let (hub, dir) = fixture();
        let mut other = hub.store.bot("bot").unwrap().unwrap().config;
        other.connectors = vec!["fixture".into()];
        let other = hub.create_bot(other).unwrap()["id"].as_str().unwrap().to_owned();
        let args = json!({"connectorId":"fixture","reason":"Connect the test service"});
        let waits = call(&hub, &other, "request_connection", &args).await.unwrap();
        let args = json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Connect"});
        let asked = call(&hub, "bot", "request_secret", &args).await.unwrap();
        finish(&hub, &json!({"entryId":asked["requestId"],"value":"test-private-key"})).await.unwrap();
        completes(&hub, waits["requestId"].as_str().unwrap(), "the first bot's card").await;
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn asking_for_the_same_again_leaves_one_card_to_answer() {
        let (hub, dir) = fixture();
        let mut asked = Vec::new();
        for site in ["github.com", "gitlab.com", "github.com"] {
            let r = call(&hub, "bot", "request_login", &json!({"site":site,"reason":"Sign in"})).await.unwrap();
            asked.push(r["requestId"].as_str().unwrap().to_owned());
        }
        let reads = asked.iter().map(|id| hub.store.entry(id).unwrap().data["connectionRequest"]["status"].clone());
        assert_eq!(reads.collect::<Vec<_>>(), ["cancelled", "pending", "pending"]);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_request_in_a_group_goes_with_the_bot_that_asked() {
        let (hub, dir) = fixture();
        let mut other = hub.store.bot("bot").unwrap().unwrap().config;
        other.id = "other".into();
        hub.store.save_bot(&other).unwrap();
        let group = json!({"id":"","kind":"group","name":"Crew","members":["bot","other"]});
        let group = hub.create_bot(serde_json::from_value(group).unwrap()).unwrap()["id"].as_str().unwrap().to_owned();
        for member in ["bot", "other"] {
            let chat = crate::chat::group::chats::sync(&hub, &group, &hub.store.bot(member).unwrap().unwrap().config);
            let chat = chat.unwrap();
            hub.set_runtime(&chat, |r| r.lane = Some(Lane::main(&group)));
            call(&hub, &chat, "request_login", &json!({"site":"github.com","reason":"Sign in"})).await.unwrap();
        }
        expire_old(&hub, now_ms()).await.unwrap();
        assert_eq!(hub.store.badge(&group, i64::MAX).waiting, 2, "each asked for itself");
        hub.update_bot(&json!({"id":group,"members":["other"]})).unwrap();
        expire_old(&hub, now_ms()).await.unwrap();
        let waiting = hub.store.waiting_cards(&group).unwrap();
        let asker = |card: &Entry| card.data["connectionRequest"]["botId"].clone();
        assert_eq!(waiting.iter().map(asker).collect::<Vec<_>>(), ["other"]);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn removing_a_connector_closes_the_requests_that_wait_for_it() {
        let (hub, dir) = fixture();
        super::super::update_connectors(&hub.store, |all| {
            all[0].registry_name = Some("io.example/fixture".into());
            Ok(())
        })
        .unwrap();
        let request = |kind: RequestKind, connector: Option<&str>, registry: Option<&str>| {
            let data = json!({"text":"Connect","connectionRequest":{"kind":kind,"status":RequestStatus::Pending,
                "title":"Fixture","botId":"bot","connectorId":connector,"registryName":registry}});
            hub.add_entry(&Lane::main("bot"), EntryKind::Notice, 0, &data).unwrap().id
        };
        let its = [
            request(RequestKind::Connection, Some("fixture"), Some("io.example/fixture")),
            request(RequestKind::Secret, Some("fixture"), None),
            request(RequestKind::Connection, None, Some("io.example/fixture")),
        ];
        let others = [
            request(RequestKind::Connection, Some("other"), None),
            request(RequestKind::Connection, None, Some("io.example/other")),
            request(RequestKind::App, Some("composio-gmail"), None),
            request(RequestKind::Login, None, None),
        ];
        assert_eq!(hub.store.badge("bot", i64::MAX).waiting, 7);
        crate::api::dispatch(&hub, &crate::api::devices::Caller::Local, "removeConnector", json!({"id":"fixture"}))
            .await
            .unwrap();
        let status = |id: &String| hub.store.entry(id).unwrap().data["connectionRequest"]["status"].clone();
        assert!(its.iter().all(|id| status(id) == "cancelled"), "{:?}", its.each_ref().map(status));
        assert!(others.iter().all(|id| status(id) == "pending"), "{:?}", others.each_ref().map(status));
        assert_eq!(hub.store.badge("bot", i64::MAX).waiting, 4, "the bot's dot counts them no more");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The check of a connector can take a while, in which the user may remove it.
    #[tokio::test]
    async fn removing_a_connector_while_its_request_is_checked_keeps_the_request_cancelled() {
        let (hub, dir) = fixture();
        let held = dir.join("checking");
        super::super::update_connectors(&hub.store, |all| {
            all[0].env.insert("HOLD_FILE".into(), held.to_string_lossy().into_owned());
            Ok(())
        })
        .unwrap();
        let args = json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Connect"});
        let asked = call(&hub, "bot", "request_secret", &args).await.unwrap();
        let id = asked["requestId"].as_str().unwrap();
        let submitted = json!({"entryId":id,"value":"test-private-key"});
        let remove = async {
            tokio::time::timeout(std::time::Duration::from_secs(30), async {
                while !held.exists() {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("the check starts the connector");
            let local = crate::api::devices::Caller::Local;
            crate::api::dispatch(&hub, &local, "removeConnector", json!({"id":"fixture"})).await.unwrap();
            std::fs::remove_file(&held).unwrap();
        };
        let (finished, ()) = tokio::join!(finish(&hub, &submitted), remove);
        assert_eq!(hub.store.entry(id).unwrap().data["connectionRequest"]["status"], "cancelled");
        assert!(finished.is_err(), "the client hears that the request is closed");
        assert!(hub.store.entry(&format!("connection-ack-{id}")).is_none(), "the bot isn't told it is connected");
        assert!(!hub.store.bot("bot").unwrap().unwrap().config.connectors.contains(&"fixture".to_owned()));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_bots_reason_on_a_request_card_is_not_codyncs_own_words() {
        let (hub, dir) = fixture();
        let args = json!({"site":"github.com","reason":"Sign in to GitHub"});
        let r = call(&hub, "bot", "request_login", &args).await.unwrap();
        let card = hub.store.entry(r["requestId"].as_str().unwrap()).unwrap();
        assert_eq!(asks(&card), Some(("Sign in to GitHub".into(), false)), "a phone shows it as the bot wrote it");
        let mut sign_in = card.clone();
        sign_in.data = json!({"text": "Sign in to Cursor.", "connectionRequest": {"kind": RequestKind::Agent}});
        assert_eq!(asks(&sign_in), Some(("Sign in to Cursor.".into(), true)), "Codync's own card");
        sign_in.data = json!({"text": "Hello"});
        assert_eq!(asks(&sign_in), None, "no request card");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn saved_login_resumes_the_bot_without_its_password() {
        let (hub, dir) = fixture();
        let r = call(
            &hub,
            "bot",
            "request_login",
            &json!({"site":"https://www.GitHub.com/login","reason":"Sign in to open the PR"}),
        )
        .await
        .unwrap();
        let id = r["requestId"].as_str().unwrap();
        let done = finish(&hub, &json!({"entryId":id,"username":"kevin","value":"hunter2-private"})).await.unwrap();
        assert_eq!(done["entry"]["data"]["connectionRequest"]["status"], "ready");
        let listed = call(&hub, "bot", "list_logins", &json!({})).await.unwrap();
        assert_eq!(listed["items"][0]["site"], "github.com");
        assert_eq!(listed["items"][0]["username"], "kevin");
        assert!(!listed.to_string().contains("hunter2-private"));
        assert!(!hub.store.kv_read("logins").unwrap().unwrap().contains("hunter2-private"));
        let history = hub.store.history("bot", i64::MAX, 100).unwrap();
        let history = serde_json::to_string(&history).unwrap();
        assert!(history.contains("type_login") && !history.contains("hunter2-private"));
        // The chat shows the note as written; a resend of it reads the tagged note the bot heard.
        let ack = hub.store.entry(&format!("connection-ack-{id}")).unwrap();
        let told = NoteKind::Login.element().data(ack.data["text"].as_str().unwrap()).to_string();
        assert_eq!(ack.data[TOLD], told);
        assert_eq!(ack.data["ours"], true, "each app shows Codync's sentence in its own language");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn cancellation_rejects_later_secret_submission() {
        let (hub, dir) = fixture();
        let r = call(
            &hub,
            "bot",
            "request_secret",
            &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Test"}),
        )
        .await
        .unwrap();
        let id = &r["requestId"];
        finish(&hub, &json!({"entryId":id,"cancel":true})).await.unwrap();
        assert!(finish(&hub, &json!({"entryId":id,"value":"test-private-key"})).await.is_err());
        assert!(connectors(&hub.store).unwrap()[0].env.is_empty());
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn failed_verification_does_not_enable_connector_or_resume() {
        let (hub, dir) = fixture();
        let r = call(
            &hub,
            "bot",
            "request_secret",
            &json!({"connectorId":"fixture","field":"API_KEY","location":"env","reason":"Test"}),
        )
        .await
        .unwrap();
        let id = r["requestId"].as_str().unwrap();
        assert!(finish(&hub, &json!({"entryId":id,"value":"wrong"})).await.is_err());
        assert_eq!(hub.store.entry(id).unwrap().data["connectionRequest"]["status"], "pending");
        assert_eq!(hub.store.bot("bot").unwrap().unwrap().config.connectors.len(), 0);
        assert!(hub.store.entry(&format!("connection-ack-{id}")).is_none());
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
