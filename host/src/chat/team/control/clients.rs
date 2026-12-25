//! The outside apps the user lets drive this computer's work over MCP: each one's grant (kv `mcp.clients`), with its
//! token kept only as a hash; its level is its row in the access rules (`app:<id>`, `crate::access`), as a session's
//! here and a cloud assistant's are theirs. What each call leaves behind (the audit, replays, the rate) is
//! [`super::calls`]'s.
//! Every app is its own principal: its token works on the `codync` MCP tools alone, never on another host method
//! (the API takes only the computer's own token).

use super::access::{Code, Level, Refusal, Scope};
use super::calls::{audit, recent};
use crate::LockExt;
use crate::access::{self as rules, Kind, Row, Sender};
use crate::hub::Hub;
use crate::store::{BotConfig, Store, now_ms};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const KV: &str = "mcp.clients";
/// What every app's token starts with, so a leaked one is recognized for what it is.
pub const TOKEN_PREFIX: &str = "cdy_mcp_";
pub(super) const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How long a new app's access lasts, and a renewal.
pub const DEFAULT_DAYS: i64 = 30;
pub const MAX_DAYS: i64 = 90;
const MAX_CLIENTS: usize = 50;
const MAX_LABEL: usize = 60;

/// The id a session on this computer without a token acts under, and the cloud assistant's.
pub const LOCAL: &str = "local";
pub const CLOUD: &str = "cloud";

/// One app the user let in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    pub id: String,
    pub label: String,
    pub scopes: Vec<Scope>,
    /// The bots whose threads it may start and see; `*` every bot.
    pub bots: Vec<String>,
    /// Folders beyond the bots' projects it may start a thread in, canonical.
    #[serde(default)]
    pub folders: Vec<String>,
    /// It may start threads without a bot (on any agent here).
    pub plain_threads: bool,
    pub created_at: i64,
    pub expires_at: i64,
    #[serde(default)]
    pub last_used_at: Option<i64>,
    #[serde(default)]
    pub revoked_at: Option<i64>,
    /// sha256 of its token, hex.
    token_hash: String,
}

impl Client {
    /// What every listing shows: never the token or its hash; its level from its row in `rows`.
    pub fn json(&self, rows: &[Row]) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.remove("tokenHash");
            o.insert("runs".into(), self.runs().into());
            o.insert("access".into(), json!(rules::level(rows, &Sender::App(self.id.clone()), &[])));
        }
        v
    }

    /// It may run routines and workflows (at Allow): the switch the settings show beside its level.
    pub fn runs(&self) -> bool {
        RUNS.iter().all(|s| self.scopes.contains(s))
    }
}

/// Who calls, as one call sees it.
#[derive(Clone, Debug)]
pub struct Principal {
    pub id: String,
    /// How a thread it starts shows ("Started by <label>").
    pub label: String,
    /// Who it is to the access rules.
    pub sender: Sender,
    /// The rules that apply to it now (none of a cloud assistant's while this computer isn't in the account).
    pub rows: Vec<Row>,
    /// The most the rules let it do with any bot here (before its own limit): what lets a call in at all. What it
    /// does is held to each bot's row ([`Self::level_on`]), or without one to its catch-all ([`Self::level_anywhere`]).
    pub approved: Level,
    pub scopes: Vec<Scope>,
    /// The bots it may reach; `None` every one.
    pub bots: Option<Vec<String>>,
    pub folders: Vec<PathBuf>,
    pub plain_threads: bool,
    /// The cloud assistant app a call came through, as the cloud names it (its OAuth client), for the record.
    pub via: Option<String>,
    /// The session on this computer a call without a token came from: its `clientRequestId`s are its own.
    pub session: Option<String>,
    /// Where the answers to what it sends wait (none in a call that sends nothing).
    pub inbox: Option<Inbox>,
}

/// Where a caller's answers wait, and whose running requests they are (`assistant::Asker`).
#[derive(Clone, Debug)]
pub struct Inbox {
    pub asker: String,
    pub mailbox: String,
}

impl Principal {
    /// One of the user's apps, sessions or cloud assistants, at the level its rows in `rows` give it.
    pub fn new(id: &str, label: &str, sender: Sender, rows: Vec<Row>) -> Self {
        Self {
            id: id.to_owned(),
            label: label.to_owned(),
            approved: rules::widest(&rows, &sender),
            sender,
            rows,
            scopes: vec![Scope::Threads, Scope::Routines, Scope::Workflows],
            bots: None,
            folders: Vec::new(),
            plain_threads: true,
            via: None,
            session: None,
            inbox: None,
        }
    }

    /// A cloud assistant, whose calls come through the Codync cloud.
    pub fn is_cloud(&self) -> bool {
        matches!(self.sender, Sender::Cloud(_))
    }

    /// What it may do with `bot`: its row for the bot, never above what lets it in.
    pub fn level_on(&self, bot: &BotConfig) -> Level {
        rules::on_bot_in(&self.rows, &self.sender, bot, None).min(self.approved)
    }

    /// What it may do where no bot's row applies (a thread without a bot, a workflow): the rows naming any agent.
    pub fn level_anywhere(&self) -> Level {
        rules::level(&self.rows, &self.sender, &[]).min(self.approved)
    }

    /// What it may do with `cfg`'s threads: its row for the bot, or for the box of threads without one, the rows
    /// naming any agent.
    pub fn level_in(&self, cfg: &BotConfig) -> Level {
        if cfg.plain { self.level_anywhere() } else { self.level_on(cfg) }
    }

    pub fn reaches(&self, bot: &BotConfig) -> bool {
        self.level_on(bot) >= Level::Read && listed(self.bots.as_deref(), Some(&bot.id))
    }

    /// Whether `bot` is one of the bots it may use (start threads on, run routines of): a bot of the user's list it
    /// reaches, never the box of threads without a bot, a thread or a group.
    pub fn uses(&self, bot: &BotConfig) -> bool {
        !bot.plain && !bot.hidden && !bot.is_thread() && !bot.is_group() && self.reaches(bot)
    }

    pub fn may(&self, scope: Scope) -> bool {
        self.scopes.contains(&scope)
    }
}

/// Whether an app's list of bots (`None`: every one) holds the bot `id`, or, for `None`, every bot (`*`).
pub fn listed(bots: Option<&[String]>, id: Option<&str>) -> bool {
    bots.is_none_or(|ids| ids.iter().any(|b| b == "*" || id == Some(b.as_str())))
}

fn hash(token: &str) -> String {
    crate::chat::files::digest_hex(&Sha256::digest(token.as_bytes()))
}

fn load(store: &Store) -> Vec<Client> {
    store.kv_get(KV).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// One change at a time to the list.
fn change<T>(store: &Store, f: impl FnOnce(&mut Vec<Client>) -> Result<T>) -> Result<T> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.locked();
    let mut all = load(store);
    let out = f(&mut all)?;
    store.kv_set(KV, &serde_json::to_string(&all)?)?;
    Ok(out)
}

/// The apps still let in, `(id, label)`, for the access rules' Apps.
pub fn active(store: &Store) -> Vec<(String, String)> {
    load(store).into_iter().filter(|c| c.revoked_at.is_none()).map(|c| (c.id, c.label)).collect()
}

/// Whether active, non-expired app `id` has `scope`.
pub fn has_scope(store: &Store, id: &str, scope: Scope) -> bool {
    working(store, id).is_some_and(|c| c.scopes.contains(&scope))
}

/// Whether active, non-expired app `id` may reach `bot` at all (its access rules then say how far).
pub fn reaches(store: &Store, id: &str, bot: &str) -> bool {
    working(store, id).is_some_and(|c| c.bots.iter().any(|b| b == "*" || b == bot))
}

/// Whether active, non-expired app `id` may reach the threads of `bot` ([`reaches`]), or for the box of threads without
/// a bot, may have those.
pub fn reaches_threads(store: &Store, id: &str, bot: &BotConfig) -> bool {
    if bot.plain { working(store, id).is_some_and(|c| c.plain_threads) } else { reaches(store, id, &bot.id) }
}

/// App `id`, unless it was disconnected or its token expired.
fn working(store: &Store, id: &str) -> Option<Client> {
    let now = now_ms();
    load(store).into_iter().find(|c| c.id == id && c.revoked_at.is_none() && c.expires_at > now)
}

/// Lets in the apps `ids`, each on every bot, for a test of what their threads may do.
#[cfg(test)]
pub fn let_in(store: &Store, ids: &[&str], scopes: &[Scope]) {
    let client = |id: &&str| {
        json!({"id": id, "label": format!("App {id}"), "scopes": scopes, "bots": ["*"], "plainThreads": true,
            "createdAt": 0, "expiresAt": i64::MAX, "tokenHash": "h"})
    };
    let all: Vec<Value> = ids.iter().map(client).collect();
    store.kv_set(KV, &json!(all).to_string()).expect("saved");
}

/// `mcpClients`: every app, without its token, with its level and what it did lately.
pub fn list(store: &Store) -> Value {
    let audit = audit(store);
    let rows = rules::load(store);
    let clients: Vec<Value> = load(store)
        .iter()
        .map(|c| {
            let mut v = c.json(&rows);
            v["recent"] = recent(&audit, &c.id);
            v
        })
        .collect();
    json!({"clients": clients, "recent": {LOCAL: recent(&audit, LOCAL), CLOUD: recent(&audit, CLOUD)}})
}

/// Gives app `id` `level`: its one row in the access rules (`app:<id> → *`).
fn set_level(hub: &Hub, id: &str, level: Level) -> Result<()> {
    rules::change(&hub.store, |rows| {
        let from = format!("app:{id}");
        rows.retain(|r| !(r.from == from && r.to == "*"));
        rows.push(Row::new(from, "*", level));
        Ok(())
    })?;
    rules::api::applied(hub);
    Ok(())
}

/// What `mcpClientCreate` and `mcpClientUpdate` take.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Grant {
    pub label: Option<String>,
    pub access: Option<Level>,
    pub scopes: Option<Vec<Scope>>,
    pub bots: Option<Vec<String>>,
    pub folders: Option<Vec<String>>,
    pub plain_threads: Option<bool>,
    /// Days from now it stops working.
    pub days: Option<i64>,
    /// It works for [`DEFAULT_DAYS`] from now.
    pub renew: bool,
    /// Adds (true) or takes away (false) the routines and workflows scopes, keeping the others.
    pub runs: Option<bool>,
}

/// The scopes the settings' one switch gives or takes: running the owner's routines and workflows.
const RUNS: [Scope; 2] = [Scope::Routines, Scope::Workflows];

impl Grant {
    fn apply(self, store: &Store, client: &mut Client, now: i64) -> Result<()> {
        if let Some(label) = self.label {
            let label = label.trim();
            ensure!(!label.is_empty() && label.chars().count() <= MAX_LABEL, "a name of 1 to {MAX_LABEL} characters");
            label.clone_into(&mut client.label);
        }
        if let Some(mut scopes) = self.scopes {
            scopes.dedup();
            client.scopes = scopes;
        }
        if let Some(runs) = self.runs {
            client.scopes.retain(|s| !RUNS.contains(s));
            if runs {
                client.scopes.extend(RUNS);
            }
        }
        if let Some(bots) = self.bots {
            let known = |id: &String| id == "*" || store.bot(id).ok().flatten().is_some_and(|r| !r.deleted);
            ensure!(bots.iter().all(known), "unknown bot");
            client.bots = bots;
        }
        if let Some(folders) = self.folders {
            client.folders = folders.iter().map(|f| allowed_folder(f)).collect::<Result<_>>()?;
        }
        if let Some(plain) = self.plain_threads {
            client.plain_threads = plain;
        }
        if let Some(days) = self.days.or(self.renew.then_some(DEFAULT_DAYS)) {
            ensure!((1..=MAX_DAYS).contains(&days), "it lasts 1 to {MAX_DAYS} days");
            client.expires_at = now + days * DAY_MS;
        }
        Ok(())
    }
}

/// A folder the user lets an app work in: a full path to a folder that exists, canonical, never Codync's own data.
pub fn allowed_folder(folder: &str) -> Result<String> {
    let path = Path::new(folder);
    ensure!(path.is_absolute(), "a folder is a full path");
    let real = std::fs::canonicalize(path).with_context(|| format!("no folder {folder}"))?;
    ensure!(real.is_dir(), "{folder} isn't a folder");
    let data = std::fs::canonicalize(crate::service::data_dir()).unwrap_or_else(|_| crate::service::data_dir());
    ensure!(
        !real.starts_with(&data) && !data.starts_with(&real),
        "Codync's own data folder is never an app's to work in"
    );
    Ok(real.to_string_lossy().into_owned())
}

/// What a coding agent runs to reach this computer as the app: its token in the environment, never in its arguments.
pub fn command(token: &str) -> String {
    format!("CODYNC_MCP_TOKEN={token} codync-host mcp network")
}

/// `mcpClientCreate`: a new app, and its token, which is shown this once and never kept. What the grant leaves out
/// is what every client gives a new app: Auto, threads on every bot and without one, for [`DEFAULT_DAYS`].
pub fn create(hub: &Hub, grant: Grant) -> Result<(Value, String)> {
    let now = now_ms();
    let mut client = Client {
        id: uuid::Uuid::new_v4().to_string(),
        label: String::new(),
        scopes: vec![Scope::Threads],
        bots: vec!["*".into()],
        folders: Vec::new(),
        plain_threads: true,
        created_at: now,
        expires_at: now + DEFAULT_DAYS * DAY_MS,
        last_used_at: None,
        revoked_at: None,
        token_hash: String::new(),
    };
    ensure!(grant.label.is_some(), "an app needs a name");
    let level = grant.access;
    grant.apply(&hub.store, &mut client, now)?;
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|_| anyhow::anyhow!("couldn't make a token"))?;
    let token = format!("{TOKEN_PREFIX}{}", crate::chat::files::digest_hex(&secret));
    client.token_hash = hash(&token);
    let id = client.id.clone();
    change(&hub.store, |all| {
        all.retain(|c| c.revoked_at.is_none() || now - c.revoked_at.unwrap_or(now) < MAX_DAYS * DAY_MS);
        ensure!(all.iter().filter(|c| c.revoked_at.is_none()).count() < MAX_CLIENTS, "at most {MAX_CLIENTS} apps");
        all.push(client.clone());
        Ok(())
    })?;
    match level {
        Some(level) => set_level(hub, &id, level)?,
        // The apps' view lists it at the default.
        None => crate::network::emit(hub),
    }
    let shown = client.json(&rules::load(&hub.store));
    crate::analytics::capture(hub, crate::analytics::Event::McpClientCreated, props(&shown));
    Ok((shown, token))
}

fn props(client: &Value) -> serde_json::Map<String, Value> {
    let p = json!({"access": client["access"], "scopes": client["scopes"], "plainThreads": client["plainThreads"],
        "allBots": client["bots"].as_array().is_some_and(|b| b.iter().any(|b| b == "*"))});
    p.as_object().cloned().unwrap_or_default()
}

/// `mcpClientUpdate`: changes what an app may do (wider or narrower), its name or how long it lasts.
pub fn update(hub: &Hub, id: &str, grant: Grant) -> Result<Value> {
    let store = &hub.store;
    let level = grant.access;
    let client = change(store, |all| {
        let client = all.iter_mut().find(|c| c.id == id && c.revoked_at.is_none()).context("unknown app")?;
        grant.apply(store, client, now_ms())?;
        Ok(client.clone())
    })?;
    if let Some(level) = level {
        set_level(hub, id, level)?;
    }
    Ok(client.json(&rules::load(store)))
}

/// `mcpClientRevoke`: the app's token stops working at once. Never capped: any device that may list apps may.
pub fn revoke(hub: &Hub, id: &str) -> Result<()> {
    change(&hub.store, |all| {
        let client = all.iter_mut().find(|c| c.id == id).context("unknown app")?;
        client.revoked_at.get_or_insert(now_ms());
        Ok(())
    })?;
    if rules::forget(&hub.store, Kind::App, id)? {
        rules::api::applied(hub);
    } else {
        // Its row in the apps' view goes all the same.
        crate::network::emit(hub);
    }
    crate::analytics::capture(hub, crate::analytics::Event::McpClientRevoked, serde_json::Map::new());
    Ok(())
}

/// The app `token` stands for, while it works; refused once revoked or expired.
fn by_token(store: &Store, token: &str) -> Result<Client> {
    let wanted = hash(token);
    let now = now_ms();
    change(store, |all| {
        // Hashes of 256-bit random tokens: a timing difference tells nothing worth having.
        let client = all.iter_mut().find(|c| c.token_hash == wanted).ok_or_else(|| {
            Refusal::err(Code::Revoked, "this Codync MCP token isn't valid here: make a new one in Codync's settings")
        })?;
        if client.revoked_at.is_some() {
            return Err(Refusal::err(Code::Revoked, "this app's access was removed in Codync's settings"));
        }
        if client.expires_at <= now {
            return Err(Refusal::err(Code::Expired, "this app's access expired: renew it in Codync's settings"));
        }
        client.last_used_at = Some(now);
        Ok(client.clone())
    })
}

/// Who a call over `codync-host mcp network` is: the app its token names, else the session at `address` on this
/// computer (`session:<address>` to the rules).
pub fn local(store: &Store, token: Option<&str>, address: &str) -> Result<Principal> {
    let rows = rules::load(store);
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        // interface-text-ok: a sender's name, put where an app's own label goes ("Started by {name} (MCP)")
        return Ok(Principal::new(LOCAL, "a session on this computer", Sender::Session(address.to_owned()), rows));
    };
    let c = by_token(store, token)?;
    Ok(Principal {
        scopes: c.scopes,
        bots: Some(c.bots),
        folders: c.folders.into_iter().map(PathBuf::from).collect(),
        plain_threads: c.plain_threads,
        ..Principal::new(&c.id, &c.label, Sender::App(c.id.clone()), rows)
    })
}

/// One cloud assistant app (`client`: its OAuth client, as the cloud says), at the level its rows give it, under its
/// own id, so one connected assistant never sees or steers another's threads.
pub fn cloud_app(hub: &Hub, client: &str) -> Principal {
    cloud_with(client, rules::rows_for(hub, &Sender::Cloud(client.to_owned())))
}

/// Cloud assistant app `client` held to `rows`.
pub fn cloud_with(client: &str, rows: Vec<Row>) -> Principal {
    // interface-text-ok: a sender's name, put where an app's own label goes ("Started by {name} (MCP)")
    let mut p = Principal::new(CLOUD, "Cloud assistant", Sender::Cloud(client.to_owned()), rows);
    // A digest of the whole client id: two ids alike in their first 200 characters stay apart, and no app's uuid can
    // ever equal it.
    p.id = format!("{CLOUD}:{}", hash(client));
    p.via = Some(codync_agent::acp::truncate(client, 200));
    p
}

#[cfg(test)]
mod tests;
