//! One table of who may do what on this computer (kv `access_rules`; [access rules](../../docs/features/codync-network.md#access-rules)):
//! rows `{from, to, access}`, the first that matches deciding. `from` is a cloud assistant (`cloud:*`,
//! `cloud:<clientId>`), a coding agent's session here (`session:*`, `session:<address>`), an outside app with a
//! token (`app:<id>`), or an agent on another computer (`<agent>@<computer>` or `*`, with its network); `to` is one
//! of this computer's bots (its id or address) or sessions, or `*`. Each network's rows are its node's rules
//! (`Node::set_rules`), so the network crate checks them as before.

pub mod api;
pub mod migrate;
#[cfg(test)]
mod tests;

use crate::LockExt;
use crate::store::{BotConfig, Store};
use anyhow::{Result, bail, ensure};
use codync_network::rules::ANY;
use codync_network::{Access, Rule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;

const KV: &str = "access_rules";
/// The cloud rows an older app's Cloud assistants switch turned off, kept for when it turns them on again.
const ASIDE_KV: &str = "access_rules_aside";
/// The most rows the table holds (each network's still at most `codync_network::rules::MAX_RULES`).
const MAX_ROWS: usize = 400;
/// A `from` or `to`'s longest, in bytes (a cloud client id is a URL).
const MAX_PART: usize = 300;

/// How far a sender may go with an agent here, least first.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Deny,
    /// It lists and reads (`list_bots`, `thread_list`, `thread_read`, `thread_wait`, `worker_capabilities`) and
    /// sends nothing. Stored threads from before the table say `readOnly`.
    #[serde(alias = "readOnly")]
    Read,
    /// What it asks for runs with every request an approval card, its agent in its most careful mode.
    Ask,
    /// As Ask, its agent in its own auto mode: it does by itself what it judges safe.
    Auto,
    /// As the agent is set to work; with the matching scopes, also the owner's routines and workflows.
    #[serde(alias = "full")]
    Allow,
}

impl Level {
    pub const ALL: [Self; 5] = [Self::Deny, Self::Read, Self::Ask, Self::Auto, Self::Allow];
    /// What another computer's row can take: a letter is let in or not, under a ceiling or not; never read only.
    pub const COMPUTER: [Self; 4] = [Self::Deny, Self::Ask, Self::Auto, Self::Allow];
    /// What a row to a session's mailbox can take: a session can't be held to a ceiling, so a letter is delivered or
    /// not (`network::sessions::LEVELS`).
    pub const MAILBOX: [Self; 2] = [Self::Deny, Self::Allow];

    pub fn word(self) -> &'static str {
        match self {
            Self::Deny => "deny",
            Self::Read => "read",
            Self::Ask => "ask",
            Self::Auto => "auto",
            Self::Allow => "allow",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        serde_json::from_value(Value::String(word.to_owned())).ok()
    }

    /// The level on the network's scale (`Access`, strictest greatest): read sends nothing, so a letter at it is denied.
    pub fn access(self) -> Access {
        match self {
            Self::Deny | Self::Read => Access::Deny,
            Self::Ask => Access::Ask,
            Self::Auto => Access::Auto,
            Self::Allow => Access::Allow,
        }
    }

    /// A network level on this scale.
    pub fn of(access: Access) -> Self {
        match access {
            Access::Deny => Self::Deny,
            Access::Ask => Self::Ask,
            Access::Auto => Self::Auto,
            Access::Allow => Self::Allow,
        }
    }

    /// Whether a sender at it may start work on an agent here (`message_bot`, a letter).
    pub fn sends(self) -> bool {
        self >= Self::Ask
    }
}

/// The stricter of two network levels.
pub fn stricter(a: Access, b: Access) -> Access {
    a.max(b)
}

/// Who a row is about, by its `from`.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Cloud,
    Session,
    App,
    Computer,
}

impl Kind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Cloud => "cloud:",
            Self::Session => "session:",
            Self::App => "app:",
            Self::Computer => "",
        }
    }

    /// The levels a row of this kind can take, sent with the rows.
    pub fn levels(self) -> &'static [Level] {
        match self {
            Self::Computer => &Level::COMPUTER,
            _ => &Level::ALL,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Cloud => "cloud",
            Self::Session => "session",
            Self::App => "app",
            Self::Computer => "computer",
        }
    }
}

/// One row of the table.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub from: String,
    pub to: String,
    pub access: Level,
    /// The network of another computer's row (`network::Slot::id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
}

impl Row {
    pub fn new(from: impl Into<String>, to: impl Into<String>, access: Level) -> Self {
        Self { from: from.into(), to: to.into(), access, network: None }
    }

    pub fn kind(&self) -> Kind {
        [Kind::Cloud, Kind::Session, Kind::App]
            .into_iter()
            .find(|k| self.from.starts_with(k.prefix()))
            .unwrap_or(Kind::Computer)
    }

    /// What `from` names after its kind: a client id, an address, an app's id, or `*`.
    pub fn who(&self) -> &str {
        &self.from[self.kind().prefix().len()..]
    }

    /// Another computer's rule as a row of `network`.
    pub fn of_rule(rule: &Rule, network: &str) -> Self {
        let from = if rule.from_agent == ANY && rule.from_computer == ANY {
            ANY.to_owned()
        } else {
            format!("{}@{}", rule.from_agent, rule.from_computer)
        };
        Self { from, to: rule.to_agent.clone(), access: Level::of(rule.access), network: Some(network.to_owned()) }
    }

    /// Another computer's row as its network's rule.
    pub fn rule(&self) -> Result<Rule> {
        Rule::new(self.access.access(), &self.from, &self.to)
    }

    fn fits(&self, sender: &Sender, names: &[&str]) -> bool {
        let (kind, id) = sender.parts();
        let who = self.who();
        self.kind() == kind
            && (who == ANY || who.eq_ignore_ascii_case(id))
            && (self.to == ANY || names.iter().any(|n| self.to.eq_ignore_ascii_case(n)))
    }

    /// Whether it names any sender of its kind and any agent here.
    pub fn is_catch_all(&self) -> bool {
        self.who() == ANY && self.to == ANY
    }

    fn check(&self) -> Result<()> {
        for part in [&self.from, &self.to] {
            ensure!(
                !part.is_empty() && part.len() <= MAX_PART && !part.contains(char::is_whitespace),
                "each part of a rule is a name or *, without spaces"
            );
        }
        let kind = self.kind();
        ensure!(!self.who().is_empty(), "a rule names whom it is from");
        ensure!(kind.levels().contains(&self.access), "a {} rule can't be {}", kind.word(), self.access.word());
        if kind == Kind::Computer {
            ensure!(self.network.is_some(), "another computer's rule names its network");
            return self.rule().map(drop);
        }
        ensure!(self.network.is_none(), "only another computer's rule names a network");
        Ok(())
    }
}

/// Who asks, as the rows name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sender {
    /// A cloud assistant, by its OAuth client.
    Cloud(String),
    /// A coding agent's session here, by its address.
    Session(String),
    /// An outside app with a token, by its id.
    App(String),
}

impl Sender {
    fn parts(&self) -> (Kind, &str) {
        match self {
            Self::Cloud(id) => (Kind::Cloud, id),
            Self::Session(id) => (Kind::Session, id),
            Self::App(id) => (Kind::App, id),
        }
    }

    /// What it gets where no row names it: `auto` wherever it can be held to it; a cloud assistant nothing until the
    /// user lets cloud assistants in.
    pub fn default_level(&self) -> Level {
        match self {
            Self::Cloud(_) => Level::Deny,
            Self::Session(_) | Self::App(_) => Level::Auto,
        }
    }
}

/// What `sender` may do with the agent `names` names (a bot's id and address, a session's address): the first row
/// that matches, else its default. No names: what it may do with any agent no row of its own names.
pub fn level(rows: &[Row], sender: &Sender, names: &[&str]) -> Level {
    rows.iter().find(|r| r.fits(sender, names)).map_or_else(|| sender.default_level(), |r| r.access)
}

/// The most `sender` may do with any agent here: what lets a call in at all, before each agent's own row narrows it.
pub fn widest(rows: &[Row], sender: &Sender) -> Level {
    let (kind, id) = sender.parts();
    let named =
        rows.iter().filter(|r| r.kind() == kind && r.to != ANY && (r.who() == ANY || r.who().eq_ignore_ascii_case(id)));
    named.map(|r| r.access).fold(level(rows, sender, &[]), Level::max)
}

/// The table as saved.
pub fn load(store: &Store) -> Vec<Row> {
    let Some(text) = store.kv_get(KV) else { return Vec::new() };
    serde_json::from_str(&text).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the access rules; none apply");
        Vec::new()
    })
}

/// The rows that apply to `sender` now: none of a cloud assistant's while this computer isn't in the user's account.
pub fn rows_for(hub: &crate::hub::Hub, sender: &Sender) -> Vec<Row> {
    if matches!(sender, Sender::Cloud(_)) && !crate::chat::team::assistant::available(hub) {
        return Vec::new();
    }
    load(&hub.store)
}

/// What `sender` may do with `bot` (its address `handle`) under `rows`. A cloud assistant never reaches the box of
/// threads without a bot or a thread.
pub fn on_bot_in(rows: &[Row], sender: &Sender, bot: &BotConfig, handle: Option<&str>) -> Level {
    if matches!(sender, Sender::Cloud(_)) && closed_to_cloud(bot) {
        return Level::Deny;
    }
    let names: Vec<&str> = std::iter::once(bot.id.as_str()).chain(handle).collect();
    level(rows, sender, &names)
}

/// The box of threads without a bot and the threads are never a cloud assistant's to reach.
fn closed_to_cloud(bot: &BotConfig) -> bool {
    bot.plain || bot.is_thread()
}

/// Puts rows of one kind in the order they are read: within a kind, rows naming one sender before `*`, and rows
/// naming one agent before `*`. Another computer's rows keep the order the user gave them.
fn normalize(rows: &mut [Row]) {
    rows.sort_by_key(|r| match r.kind() {
        Kind::Computer => (Kind::Computer, false, false),
        kind => (kind, r.who() == ANY, r.to == ANY),
    });
}

/// One change at a time to the table.
pub fn change<T>(store: &Store, f: impl FnOnce(&mut Vec<Row>) -> Result<T>) -> Result<T> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.locked();
    let mut rows = load(store);
    let out = f(&mut rows)?;
    ensure!(rows.len() <= MAX_ROWS, "at most {MAX_ROWS} rules");
    normalize(&mut rows);
    store.kv_set(KV, &serde_json::to_string(&rows)?)?;
    Ok(out)
}

/// Network `network`'s rows as its node's rules, in their order.
pub fn network_rules(store: &Store, network: &str) -> Vec<Rule> {
    let rows = load(store);
    rows.iter().filter(|r| r.network.as_deref() == Some(network)).filter_map(|r| r.rule().ok()).collect()
}

/// Replaces network `network`'s rows with `rules`, in their order.
pub fn set_network(store: &Store, network: &str, rules: &[Rule]) -> Result<()> {
    codync_network::rules::check_all(rules)?;
    change(store, |rows| {
        rows.retain(|r| r.network.as_deref() != Some(network));
        rows.extend(rules.iter().map(|rule| Row::of_rule(rule, network)));
        Ok(())
    })
}

/// A network this computer left takes its rows along.
pub fn drop_network(store: &Store, network: &str) -> Result<()> {
    change(store, |rows| {
        rows.retain(|r| r.network.as_deref() != Some(network));
        Ok(())
    })
}

/// The row an older app's Reachable by cloud assistants switch shows: `cloud:* → <bot> deny`.
fn bot_row(r: &Row, bot: &str) -> bool {
    r.from == "cloud:*" && r.to == bot && r.access == Level::Deny
}

/// Whether `bot`'s Reachable by cloud assistants shows on: no `cloud:* → <bot> deny` row.
pub fn open_to_cloud(rows: &[Row], bot: &BotConfig) -> bool {
    !closed_to_cloud(bot) && !rows.iter().any(|r| bot_row(r, &bot.id))
}

/// The bot editor's Reachable by cloud assistants switch: adds or removes `bot`'s one row, and nothing else (any
/// paired device may).
pub fn set_open_to_cloud(store: &Store, bot: &str, open: bool) -> Result<()> {
    change(store, |rows| {
        rows.retain(|r| !bot_row(r, bot));
        if !open {
            rows.push(Row::new("cloud:*", bot, Level::Deny));
        }
        Ok(())
    })
}

/// A deleted bot or app takes its rows along (another computer's rows name addresses, which never move).
pub fn forget(store: &Store, kind: Kind, id: &str) -> Result<()> {
    change(store, |rows| {
        rows.retain(|r| match kind {
            Kind::App => !(r.kind() == Kind::App && r.who() == id),
            _ => !(r.kind() != Kind::Computer && r.to == id),
        });
        Ok(())
    })
}

/// What older apps read as the Cloud assistants switch: a cloud row above deny.
pub fn assistants_on(store: &Store) -> bool {
    load(store).iter().any(|r| r.kind() == Kind::Cloud && r.access > Level::Deny)
}

/// The level turning cloud assistants on gives every assistant and bot (`cloud:* → *`).
pub const ON: Level = Level::Auto;

/// An older app's Cloud assistants switch. Off puts the cloud rows aside and leaves `cloud:* → * deny`; on brings back
/// the rows put aside (and any the bots' switches added since), or `cloud:* → * auto` when none let anyone in.
pub fn set_assistants(store: &Store, on: bool) -> Result<()> {
    change(store, |rows| {
        let (cloud, rest): (Vec<Row>, Vec<Row>) = rows.drain(..).partition(|r| r.kind() == Kind::Cloud);
        *rows = rest;
        if on {
            let aside: Vec<Row> =
                store.kv_get(ASIDE_KV).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            let mut back: Vec<Row> = cloud.into_iter().filter(|r| !r.is_catch_all()).collect();
            let restored: Vec<Row> =
                aside.into_iter().filter(|a| !back.iter().any(|b| b.from == a.from && b.to == a.to)).collect();
            back.extend(restored);
            if !back.iter().any(|r| r.access > Level::Deny) {
                back.retain(|r| !r.is_catch_all());
                back.push(Row::new("cloud:*", ANY, ON));
            }
            rows.extend(back);
            store.kv_delete(ASIDE_KV)?;
        } else {
            if cloud.iter().any(|r| r.access > Level::Deny) {
                store.kv_set(ASIDE_KV, &serde_json::to_string(&cloud)?)?;
            }
            rows.extend(cloud.into_iter().filter(|r| r.access == Level::Deny && !r.is_catch_all()));
            rows.push(Row::new("cloud:*", ANY, Level::Deny));
        }
        Ok(())
    })
}

/// Out of the user's account: every cloud row above deny goes, and none waits aside, so the account this computer
/// joins next is asked again.
pub fn reset_cloud(store: &Store) -> Result<()> {
    store.kv_delete(ASIDE_KV)?;
    change(store, |rows| {
        rows.retain(|r| r.kind() != Kind::Cloud || r.access == Level::Deny);
        Ok(())
    })
}

/// Checks a whole table before it replaces the old one: each row's parts and level, each network's at most
/// `MAX_RULES` rows, and cloud rows above deny only while cloud assistants can reach this computer.
pub fn check(rows: &[Row], cloud_available: bool) -> Result<()> {
    ensure!(rows.len() <= MAX_ROWS, "at most {MAX_ROWS} rules");
    for row in rows {
        row.check()?;
        if row.kind() == Kind::Cloud && row.access > Level::Deny && !cloud_available {
            bail!(
                "This computer isn't in your Codync account, so cloud assistants can't reach it: sign in and add it to \
                 your account first."
            );
        }
    }
    let mut networks: Vec<&str> = rows.iter().filter_map(|r| r.network.as_deref()).collect();
    networks.sort_unstable();
    networks.dedup();
    for network in networks {
        let count = rows.iter().filter(|r| r.network.as_deref() == Some(network)).count();
        ensure!(
            count <= codync_network::rules::MAX_RULES,
            "at most {} rules per network",
            codync_network::rules::MAX_RULES
        );
    }
    Ok(())
}

/// How many rows there are of each kind at each level (`cloud_auto`), for analytics: never whom they name.
pub fn counts(rows: &[Row]) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for r in rows {
        let key = format!("{}_{}", r.kind().word(), r.access.word());
        let n = out.get(&key).and_then(Value::as_u64).unwrap_or_default() + 1;
        out.insert(key, n.into());
    }
    out.insert("rows".into(), rows.len().into());
    out
}
