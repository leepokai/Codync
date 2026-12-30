//! One table of who may do what on this computer (kv `access_rules`; [access rules](../../docs/features/codync-network.md#access-rules)):
//! rows `{from, to, access}`, the first that matches deciding. `from` is a cloud assistant (`cloud:*`,
//! `cloud:<clientId>`), a coding agent's session here (`session:*`, `session:<address>`), an outside app with a
//! token (`app:<id>`), or an agent on another computer (`<agent>@<computer>` or `*`, with its network); `to` is one
//! of this computer's bots (its id or address) or sessions, or `*`; or, from one app, another app (`app:<id>`): how far
//! the first one's messages go in the threads the second started ([`between_apps`]). Each network's rows are its node's
//! rules (`Node::set_rules`), so the network crate checks them as before. Beside the table stand this computer's own row
//! ([`local_level`]: its threads and bots to each other) and each network's default (`network::saved::Saved`). What can't
//! be read counts as Deny, never as a default.

pub mod api;
pub mod migrate;
mod switches;
#[cfg(test)]
mod tests;

pub use switches::{assistants_on, open_to_cloud, reset_cloud, set_assistants, set_open_to_cloud, switched};

use crate::LockExt;
use crate::network::addresses::{Addresses, session_now};
use crate::store::{BotConfig, Store};
use anyhow::{Result, bail, ensure};
use codync_network::rules::ANY;
use codync_network::{Access, Rule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;

pub(crate) const KV: &str = "access_rules";
/// How far this computer's own threads and bots may go with each other; unset: Allow.
const LOCAL_KV: &str = "access_local";
/// [`local_level`] where the user set none.
pub const LOCAL_DEFAULT: Level = Level::Allow;
/// The most rows the table holds (each network's still at most `codync_network::rules::MAX_RULES`).
const MAX_ROWS: usize = 400;
/// A `from` or `to`'s longest, in bytes (a cloud client id is a URL).
pub const MAX_PART: usize = 300;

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

    /// Whether a sender at it may start work on an agent here (`send_message`, a letter).
    pub fn sends(self) -> bool {
        self >= Self::Ask
    }
}

/// The stricter of two network levels.
pub fn stricter(a: Access, b: Access) -> Access {
    a.max(b)
}

/// `access` as what holds a turn: a closed way holds it as Ask, never as unheld ([`Access::is_ceiling`]).
pub const fn holding(access: Access) -> Access {
    match access {
        Access::Deny => Access::Ask,
        held => held,
    }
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

    /// What a sender of this kind gets where no row names it: `auto` wherever it can be held to it; a cloud assistant
    /// nothing until the user lets cloud assistants in (another computer's default is its network's).
    pub fn default_level(self) -> Level {
        match self {
            Self::Cloud => Level::Deny,
            Self::Session | Self::App | Self::Computer => Level::Auto,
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
            // interface-text-ok: an address
            format!("{}@{}", rule.from_agent, rule.from_computer)
        };
        Self { from, to: rule.to_agent.clone(), access: Level::of(rule.access), network: Some(network.to_owned()) }
    }

    /// Another computer's row as its network's rule.
    pub fn rule(&self) -> Result<Rule> {
        Rule::new(self.access.access(), &self.from, &self.to)
    }

    /// The app `to` names, in a row between two apps. Such a row never matches a bot.
    pub fn to_app(&self) -> Option<&str> {
        self.to.strip_prefix(Kind::App.prefix())
    }

    /// Whether it is what any two apps without a row of their own get (`app:* → app:*`).
    fn is_any_apps(&self) -> bool {
        self.kind() == Kind::App && self.who() == ANY && self.to_app() == Some(ANY)
    }

    /// For a row that says what a sender no other row names gets: the level it has until the user changes it. Two apps
    /// are held to nothing more than their own rows (`allow`).
    pub fn default_level(&self) -> Option<Level> {
        if self.is_any_apps() {
            return Some(Level::Allow);
        }
        (self.kind() != Kind::Computer && self.is_catch_all()).then(|| self.kind().default_level())
    }

    fn fits(&self, sender: &Sender, names: &[&str]) -> bool {
        let (kind, id) = sender.parts();
        let who = self.who();
        self.kind() == kind
            && (who == ANY || who.eq_ignore_ascii_case(id))
            && (self.to == ANY || names.iter().any(|n| self.to.eq_ignore_ascii_case(n)))
    }

    /// The row with the addresses the agents here it names go by now: a session on either side, and a bot in another
    /// computer's row (every other row names a bot by its id).
    fn now(&self, book: &Addresses) -> Result<Self> {
        let mut now = self.clone();
        if self.kind() == Kind::Session
            && let Some(address) = book.session(self.who())
        {
            now.from = Sender::Session(address.to_owned()).word();
        }
        let computer = self.kind() == Kind::Computer;
        let to = if computer { book.now(&self.to)? } else { book.session(&self.to).map(str::to_owned) };
        now.to = to.unwrap_or(now.to);
        Ok(now)
    }

    /// Whether one request can match both.
    fn meets(&self, other: &Self) -> bool {
        // Another computer's agent has two parts, each its own or `*` (`Rule::new`).
        let from =
            |r: &Self| r.who().rsplit_once('@').map_or([r.who().to_owned(), ANY.into()], |(a, c)| [a.into(), c.into()]);
        let same = |a: &str, b: &str| a == ANY || b == ANY || a.eq_ignore_ascii_case(b);
        self.kind() == other.kind()
            && self.network == other.network
            && same(&self.to, &other.to)
            && from(self).iter().zip(from(other)).all(|(a, b)| same(a, &b))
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
        if let Some(to) = self.to_app().filter(|_| !self.is_any_apps()) {
            let named = |id: &str| !id.is_empty() && id != ANY;
            ensure!(
                kind == Kind::App && named(self.who()) && named(to),
                "a rule to an app names one app on each side, or any on both"
            );
            ensure!(!self.who().eq_ignore_ascii_case(to), "a rule between apps names two of them");
        }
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

    /// How a row's `from` names it (`app:<id>`, `session:<address>`, `cloud:<client>`).
    pub fn word(&self) -> String {
        let (kind, id) = self.parts();
        format!("{}{id}", kind.prefix())
    }

    /// The sender a row's `from` or a thread's `startedBy` names, when it names one (not `*`, not another computer): a
    /// session by the address it goes by now, so it is the same sender whatever it was called.
    pub fn parse(store: &Store, word: &str) -> Option<Self> {
        let row = Row::new(word, ANY, Level::Deny);
        let who = row.who().to_owned();
        if who.is_empty() || who == ANY {
            return None;
        }
        match row.kind() {
            Kind::Cloud => Some(Self::Cloud(who)),
            Kind::Session => Some(Self::Session(session_now(store, &who))),
            Kind::App => Some(Self::App(who)),
            Kind::Computer => None,
        }
    }

    /// What it gets where no row names it (`Kind::default_level`).
    pub fn default_level(&self) -> Level {
        self.parts().0.default_level()
    }
}

/// What `sender` may do with the agent `names` names (a bot's id and address, a session's address): the first row
/// that matches, else its default. No names: what it may do with any agent no row of its own names.
pub fn level(rows: &[Row], sender: &Sender, names: &[&str]) -> Level {
    rows.iter().find(|r| r.fits(sender, names)).map_or_else(|| sender.default_level(), |r| r.access)
}

/// How far messages of `from` go in the threads `to` started: the level of the row between the two apps, one direction
/// each, else the one for any two (`app:* → app:*`). None: no row, which holds them to nothing more than the apps' own
/// rules do. An app's threads talk to each other unchecked, so no row is about one app.
pub fn between_apps(rows: &[Row], from: &Sender, to: &Sender) -> Option<Level> {
    let (Sender::App(from), Sender::App(to)) = (from, to) else { return None };
    if from.eq_ignore_ascii_case(to) {
        return None;
    }
    let named = |r: &&Row| {
        r.kind() == Kind::App
            && r.who().eq_ignore_ascii_case(from)
            && r.to_app().is_some_and(|app| app.eq_ignore_ascii_case(to))
    };
    rows.iter().find(named).or_else(|| rows.iter().find(|r| r.is_any_apps())).map(|r| r.access)
}

/// The most `sender` may do with any agent here: what lets a call in at all, before each agent's own row narrows it.
pub fn widest(rows: &[Row], sender: &Sender) -> Level {
    let (kind, id) = sender.parts();
    let named =
        rows.iter().filter(|r| r.kind() == kind && r.to != ANY && (r.who() == ANY || r.who().eq_ignore_ascii_case(id)));
    let named = named.filter(|r| r.to_app().is_none());
    named.map(|r| r.access).fold(level(rows, sender, &[]), Level::max)
}

/// The table as saved. One that can't be read closes every sender out ([`closed`]).
pub fn load(store: &Store) -> Vec<Row> {
    read(store).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the access rules; everyone is refused");
        closed(store)
    })
}

/// [`load`], failing when the database does: a change never replaces a table it couldn't read.
fn read(store: &Store) -> Result<Vec<Row>> {
    let Some(text) = store.kv_read(KV)? else { return Ok(Vec::new()) };
    let mut rows = serde_json::from_str(&text).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't understand the access rules; everyone is refused");
        closed(store)
    });
    follow(store, &mut rows)?;
    Ok(rows)
}

/// Names each agent here in `rows` by the address it goes by now ([`Row::now`]), so a row stays with whom the user made
/// it for. Of two made for one agent under different addresses that can match the same request, the looser stays
/// behind with an earlier address: another address never frees an agent from a rule.
fn follow(store: &Store, rows: &mut [Row]) -> Result<()> {
    if rows.iter().all(|r| (r.kind() != Kind::Session || r.who() == ANY) && (r.to == ANY || r.to_app().is_some())) {
        return Ok(());
    }
    let book = Addresses::read(store)?;
    let made = rows.to_vec();
    let now = made.iter().map(|r| r.now(&book)).collect::<Result<Vec<_>>>()?;
    for (i, r) in rows.iter_mut().enumerate() {
        // One agent on that side, by another address than here.
        let renamed = |j: usize, side: fn(&Row) -> &str| {
            side(&now[i]).eq_ignore_ascii_case(side(&now[j])) && !side(&made[i]).eq_ignore_ascii_case(side(&made[j]))
        };
        let stricter = |j: usize| {
            made[j].access < made[i].access
                && now[j].meets(&now[i])
                && (renamed(j, |r| r.from.as_str()) || renamed(j, |r| r.to.as_str()))
        };
        if !(0..made.len()).any(stricter) {
            r.clone_from(&now[i]);
        }
    }
    Ok(())
}

/// The sessions' addresses `rows` name, on either side.
pub fn sessions_named(rows: &[Row]) -> Vec<String> {
    let from = rows.iter().filter(|r| r.kind() == Kind::Session).map(Row::who);
    from.chain(rows.iter().map(|r| r.to.as_str())).filter(|name| *name != ANY).map(str::to_lowercase).collect()
}

/// Deny for every sender the table is about, in place of one that can't be read: the defaults would let in whom the
/// user kept out.
fn closed(store: &Store) -> Vec<Row> {
    let kinds = [Kind::Cloud, Kind::Session, Kind::App];
    let mut rows: Vec<Row> = kinds.iter().map(|k| Row::new(format!("{}{ANY}", k.prefix()), ANY, Level::Deny)).collect();
    let any_app = format!("{}{ANY}", Kind::App.prefix());
    rows.push(Row::new(any_app.as_str(), any_app.as_str(), Level::Deny));
    let networks = crate::network::saved::load(store).into_iter();
    rows.extend(networks.map(|n| Row { network: Some(n.id), ..Row::new(ANY, ANY, Level::Deny) }));
    rows
}

/// How far this computer's own threads and bots go with each other (docs/features/codync-network.md#access-rules): the
/// user's level for them, Allow until they set one, Deny when it can't be read.
pub fn local_level(store: &Store) -> Level {
    match store.kv_read(LOCAL_KV) {
        Ok(None) => LOCAL_DEFAULT,
        Ok(Some(word)) => Level::parse(&word).unwrap_or_else(|| {
            tracing::warn!("couldn't understand this computer's own access rule; it refuses");
            Level::Deny
        }),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read this computer's own access rule; it refuses");
            Level::Deny
        }
    }
}

pub fn set_local(store: &Store, level: Level) -> Result<()> {
    store.kv_set(LOCAL_KV, level.word())
}

/// Whether `row`, sent back with the whole table, is one the apps' view filled in (`api::view`): an app's own level that
/// the table `before` doesn't have, at what the app inherited there. Saved, it would pin the app at today's default.
fn filled_in(before: &[Row], row: &Row) -> bool {
    let own = |r: &Row| r.kind() == Kind::App && r.to == ANY && r.who() != ANY;
    own(row)
        && !before.iter().any(|b| own(b) && b.who().eq_ignore_ascii_case(row.who()))
        && row.access == level(before, &Sender::App(row.who().to_owned()), &[])
}

/// The rows that apply to `sender` now: none of a cloud assistant's while this computer isn't in the user's account.
pub fn rows_for(hub: &crate::hub::Hub, sender: &Sender) -> Vec<Row> {
    if matches!(sender, Sender::Cloud(_)) && !crate::chat::team::assistant::available(hub) {
        return Vec::new();
    }
    load(&hub.store)
}

/// What `sender` may do with `bot` (its address `handle`) under `rows`. A cloud assistant never reaches the box of
/// threads without a bot or a thread, nor a bot whose Reachable by cloud assistants is off, whatever row names it.
pub fn on_bot_in(rows: &[Row], sender: &Sender, bot: &BotConfig, handle: Option<&str>) -> Level {
    if matches!(sender, Sender::Cloud(_)) && !open_to_cloud(rows, bot) {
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
    let mut rows = read(store)?;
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

/// A deleted bot or app takes its rows along (another computer's rows name addresses, which never move); whether
/// it had any.
pub fn forget(store: &Store, kind: Kind, id: &str) -> Result<bool> {
    change(store, |rows| {
        let before = rows.len();
        rows.retain(|r| match kind {
            Kind::App => !(r.kind() == Kind::App && r.who() == id || r.to_app() == Some(id)),
            _ => !(r.kind() != Kind::Computer && r.to == id),
        });
        Ok(rows.len() != before)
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
        let kind = if r.to_app().is_some() { "app_to_app" } else { r.kind().word() };
        let key = format!("{kind}_{}", r.access.word());
        let n = out.get(&key).and_then(Value::as_u64).unwrap_or_default() + 1;
        out.insert(key, n.into());
    }
    out.insert("rows".into(), rows.len().into());
    out
}
