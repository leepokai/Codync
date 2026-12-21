//! Shared host state: store, event fan-out, bot actors, push, usage.

use crate::LockExt;
use crate::agent::bot::{self, BotHandle, Cmd};
use crate::api::devices::Pairing;
use crate::remote::identity::Identity;
use crate::remote::push;
use crate::screen::Screen;
use crate::service;
use crate::store::{BotConfig, Entry, EntryKind, Lane, Store};
use crate::usage::Usage;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, watch};

mod agent_flip;
mod auto_resend;
mod bot_thread_status;
mod bots;
mod dot;
mod groups;
mod lead;
pub(crate) mod once;
mod order;
mod patch;
pub(crate) mod projects;
mod reactions;
mod sections;
mod switch;
mod sync;
mod validate;
pub use dot::Dot;
pub(crate) use patch::patched;
pub(crate) use validate::validate;

/// What a bot is doing right now (wire values: `idle` / `working` / `needsYou` / `failed`; a task's `Status` and a `Dot` use the same two words).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BotStatus {
    #[default]
    Idle,
    Working,
    NeedsYou,
    Failed,
}

#[derive(Clone, Default, Debug)]
pub struct Runtime {
    pub status: BotStatus,
    pub activity: String,
    pub started_at: Option<i64>,
    /// Where the running turn talks: its own chat or a group.
    pub lane: Option<Lane>,
    /// The user's message that started the running turn, typed in the bot's own chat; `None` for a turn a routine,
    /// a room, another bot or the host started. Memory cites it as where a fact was learned, and only such a turn
    /// may change or take out what memory says.
    pub message: Option<String>,
    /// The ACP session the running turn prompts. A memory write made there is one that session already knows.
    pub session: Option<String>,
    pub fast_mode: codync_agent::config::FastModeSupport,
    /// The fallback the bot is on; `None` on its own agent (see `agent::fallback`).
    pub agent_step: Option<AgentStep>,
    /// What a thread's agent runs apart from its turn, oldest first (`agent::bot::background_tasks`): its task waits
    /// on it.
    pub background: Vec<TrackedBackgroundTask>,
    pub(crate) pending_report: Option<crate::chat::work::PendingReport>,
    /// Keeps the actor alive without giving the reply a workflow seat or turn.
    pub(crate) independent_reply: bool,
    /// When the turn that ended last began ([`Hub::mark_turn_ended`]).
    pub(crate) ended: Option<i64>,
}

impl Runtime {
    /// Whether the turn the status still shows has ended: what it came to goes out before the status changes, so who
    /// reads it may look meanwhile.
    pub fn turn_ended(&self) -> bool {
        self.ended.is_some() && self.ended == self.started_at
    }

    /// Whether a turn runs: working, or waiting on the user within it. A chat whose turn ended with its card open
    /// needs the user too, with no turn running (`started_at` cleared).
    pub fn turn_runs(&self) -> bool {
        self.status == BotStatus::Working || (self.status == BotStatus::NeedsYou && self.started_at.is_some())
    }

    /// The agent `cfg`'s bot runs on now: a fallback's while it answers, else its own.
    pub fn agent<'a>(&'a self, cfg: &'a BotConfig) -> &'a str {
        self.agent_step.as_ref().map_or(cfg.backend.as_str(), |s| s.agent.as_str())
    }
}

/// A live background job, with its ACP session stored only on the host (including in kept-agent records).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedBackgroundTask {
    #[serde(flatten)]
    pub task: BackgroundTask,
    #[serde(default, skip_serializing_if = "BackgroundOrigin::is_legacy")]
    pub origin: BackgroundOrigin,
    /// Sessions whose same-ID job ended while this legacy job was still tracked.
    #[serde(default, rename = "completedSessions", skip_serializing_if = "BTreeSet::is_empty")]
    pub completed_sessions: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundOrigin {
    #[default]
    Legacy,
    Unscoped,
    Session(String),
    Detached,
}

impl BackgroundOrigin {
    fn is_legacy(&self) -> bool {
        *self == Self::Legacy
    }
}

impl TrackedBackgroundTask {
    pub const DETACHED_ID: &str = "detached";

    pub fn new(task: BackgroundTask, origin: BackgroundOrigin) -> Self {
        Self { task, origin, completed_sessions: BTreeSet::new() }
    }

    pub fn is_detached(&self) -> bool {
        self.origin == BackgroundOrigin::Detached || self.origin.is_legacy() && self.task.id == Self::DETACHED_ID
    }

    pub fn session(&self) -> Option<&str> {
        match &self.origin {
            BackgroundOrigin::Session(id) => Some(id),
            _ => None,
        }
    }
}

/// A piece of background work as shown to clients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTask {
    /// The agent's id for it.
    pub id: String,
    pub kind: BackgroundKind,
    /// What the agent calls it (a workflow's name, a command's description).
    pub name: String,
    /// What it does now, when the agent says (a workflow's phase and agent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    pub started_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundKind {
    Shell,
    Workflow,
    Monitor,
    Other,
}

/// The bot runs on one of its fallbacks: which, since when, and why it left the agent before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStep {
    pub step: usize,
    pub agent: String,
    /// The login profile the step runs on; none for the default one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_profile: Option<String>,
    pub model: Option<String>,
    pub since: i64,
    pub reason: Option<crate::agent::fallback::Reason>,
}

impl AgentStep {
    pub fn new(cfg: &BotConfig, step: usize, reason: Option<crate::agent::fallback::Reason>) -> Self {
        Self {
            step,
            agent: cfg.backend.clone(),
            login_profile: cfg.login_profile.clone(),
            model: cfg.model.clone(),
            since: crate::store::now_ms(),
            reason,
        }
    }
}

/// A bot's actor that doesn't run, so a command couldn't reach it ([`Hub::send_cmd`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorGone {
    /// None was started for it (or it was stopped and taken out).
    Unknown,
    /// Its actor ended by itself while still listed.
    Stopped,
}

impl std::fmt::Display for ActorGone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown bot",
            Self::Stopped => "bot stopped",
        })
    }
}

impl std::error::Error for ActorGone {}

pub struct Hub {
    pub analytics: crate::analytics::Analytics,
    pub routines: crate::routines::Routines,
    pub workflows: crate::workflows::Workflows,
    pub team: crate::chat::team::Requests,
    pub ceilings: crate::chat::team::Ceilings,
    /// Side questions' approval cards (`chat::side::cards`).
    pub side_cards: crate::chat::side::cards::Cards,
    /// Wakes the calls waiting on Codync's own actions (`crate::actions`).
    pub actions: crate::actions::Actions,
    /// The team lock: changes to the team through `manage`, one at a time.
    pub team_writes: crate::chat::manage::Writes,
    /// What outside apps' MCP calls keep while the host runs (`chat::team::control`).
    pub control: crate::chat::team::control::Control,
    pub work: crate::chat::work::Work,
    pub groups: crate::chat::group::Rooms,
    /// Held while a conversation of two bots is looked up or made (`chat::team::conversation`): one per pair.
    pub(crate) conversations: Mutex<()>,
    /// What the sides of conversations that haven't settled yet last said (`chat::team::conclusion`).
    pub(crate) unsettled: crate::chat::team::conclusion::Unsettled,
    /// Held while a thread is handed the conclusions waiting for it, before a box's lock (`chat::team::conclusion`).
    pub(crate) handing_home: Mutex<()>,
    /// The user's other computers (codync-network), once this one is in a network.
    pub network: crate::network::Network,
    /// Requests this computer's bots sent to bots on the other computers, until they're answered.
    pub waiting: crate::chat::team::remote::Waiting,
    /// The user's cloud assistant: its requests to this computer's bots and their replies.
    pub assistant: crate::chat::team::assistant::Replies,
    pub store: Store,
    pub host_id: String,
    pub identity: Identity,
    /// Loopback-only bearer token for this computer's own apps and helpers.
    pub token: String,
    pub port: u16,
    pub events: broadcast::Sender<Value>,
    /// Held across "mutate store + broadcast" so events leave in rev order. A bot's config is also settled and
    /// saved under it: `login_profiles::remove` checks a profile's bots and marks it as being removed under it.
    pub(crate) emit_lock: Mutex<()>,
    /// Held while a bot is marked deleted and its actor stopped, and while an actor is started from a saved row
    /// (`hub::bots`): the two never cross, so a deleted bot is never started again.
    actors: Mutex<()>,
    bots: Mutex<HashMap<String, BotHandle>>,
    /// `shutdown` began: no actor starts any more (a group's room turn would start one's agent as the host stops).
    stopping: AtomicBool,
    /// Turns the last host left running in their agents' shims, until each bot takes its own.
    pub adoptions: crate::agent::shim::Adoptions,
    runtime: Mutex<HashMap<String, Runtime>>,
    /// Bot → the status its Live Activities last heard (`outside_changed`).
    outside: Mutex<HashMap<String, BotStatus>>,
    pub phone_clients: AtomicUsize,
    pub usage: Mutex<Usage>,
    /// An agent became wanted: its usage is read now, not at the next poll.
    pub usage_wake: tokio::sync::Notify,
    keep_awake: Mutex<service::KeepAwake>,
    /// Generation of the authorized-device table and pairing offers: bumped on every
    /// change so open channels re-check their device (and the ACL is republished).
    pub auth: watch::Sender<u64>,
    pub pairing: Mutex<Pairing>,
    /// Phones waiting for this computer to let them in and join their account.
    pub pairing_requests: crate::remote::pairing_requests::PairingRequests,
    /// Device key -> open channels that have exchanged at least one frame.
    pub connected: Mutex<HashMap<String, usize>>,
    /// The cloud's `/v1/host/state` was applied on the current relay connection;
    /// account devices are refused until then (§4.3).
    pub cloud_synced: AtomicBool,
    pub cloud: crate::remote::cloud::Cloud,
    pub screen: Arc<Screen>,
    /// Setup terminals (installs, sign-ins).
    pub terms: Arc<crate::agent::term::Terms>,
    /// Model lists being fetched (`agentModels`).
    pub model_lists: crate::agent::auth::InFlight,
    /// MCP server lists being read (`agentMcp`).
    pub mcp_views: crate::agent::auth::InFlight,
    /// The programs bots keep running, and what they left running through their own shells.
    pub dev_servers: crate::dev_servers::DevServers,
    /// Each bot's `projectSettings`, so its snapshot never reads the disk under `emit_lock`.
    pub project_settings: crate::agent::project_settings::Cache,
    /// This hub, for work a `&self` method hands to another thread.
    me: std::sync::Weak<Self>,
}

/// What tells clients of a saved entry. A thread bot's transcript goes out under a type of its own: an app from before
/// threads skips it, and the others keep it out of the chats they list.
fn entry_event(e: &Entry) -> Value {
    if crate::store::is_side_id(&e.bot_id) {
        json!({"type": "threadEntry", "rev": e.rev, "thread": e.bot_id, "entry": e})
    } else {
        json!({"type": "entry", "rev": e.rev, "entry": e})
    }
}

impl Hub {
    /// Whether something runs that a host restart would cut off: a turn, a thread whose task waits between turns, a
    /// terminal. A bot's own chat whose card waits between turns is not: a choice left open doesn't hold back updates.
    pub fn busy(&self) -> bool {
        self.runtime
            .locked()
            .iter()
            .any(|(id, r)| r.turn_runs() || (r.status == BotStatus::NeedsYou && crate::store::is_side_id(id)))
            || self.terms.busy()
    }

    pub fn new(store: Store, host_id: String, identity: Identity, token: String, port: u16) -> Arc<Self> {
        #[cfg(test)]
        crate::agent::init_runtime();
        let (events, _) = broadcast::channel(1024);
        let screen = Arc::new(Screen::new(Screen::load_enabled(&store), events.clone()));
        let terms = Arc::new(crate::agent::term::Terms::new(events.clone()));
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            project_settings: crate::agent::project_settings::Cache::default(),
            analytics: crate::analytics::Analytics::load(&store),
            routines: crate::routines::Routines::default(),
            workflows: crate::workflows::Workflows::default(),
            team: crate::chat::team::Requests::default(),
            ceilings: crate::chat::team::Ceilings::default(),
            side_cards: crate::chat::side::cards::Cards::default(),
            actions: crate::actions::Actions::default(),
            team_writes: crate::chat::manage::Writes::default(),
            control: crate::chat::team::control::Control::default(),
            work: crate::chat::work::Work::default(),
            groups: crate::chat::group::Rooms::default(),
            conversations: Mutex::new(()),
            unsettled: crate::chat::team::conclusion::Unsettled::default(),
            handing_home: Mutex::new(()),
            network: crate::network::Network::default(),
            waiting: crate::chat::team::remote::Waiting::default(),
            assistant: crate::chat::team::assistant::Replies::default(),
            store,
            host_id,
            identity,
            token,
            port,
            events,
            emit_lock: Mutex::new(()),
            actors: Mutex::new(()),
            bots: Mutex::default(),
            runtime: Mutex::default(),
            outside: Mutex::default(),
            phone_clients: AtomicUsize::new(0),
            usage: Mutex::default(),
            usage_wake: tokio::sync::Notify::new(),
            keep_awake: Mutex::default(),
            auth: watch::Sender::new(0),
            pairing: Mutex::default(),
            pairing_requests: crate::remote::pairing_requests::PairingRequests::default(),
            connected: Mutex::default(),
            cloud_synced: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            adoptions: crate::agent::shim::Adoptions::default(),
            cloud: crate::remote::cloud::Cloud::default(),
            screen,
            terms,
            model_lists: crate::agent::auth::InFlight::default(),
            mcp_views: crate::agent::auth::InFlight::default(),
            dev_servers: crate::dev_servers::DevServers::default(),
        })
    }

    pub fn start(self: &Arc<Self>) -> Result<()> {
        // Cards from a previous run nobody can answer any more close (`Store::expire_pending_but`); queued messages go on
        // below. A kept agent's cards stay open for its requests to come back to.
        let expired = self.store.expire_pending_but(&self.adoptions.cards())?;
        let resume = crate::actions::restore(self);
        let left_queued = crate::chat::messages::left_queued(self);
        for _ in 0..expired.decisions {
            crate::chat::decision::Expiry::Restart.capture(self);
        }
        crate::chat::memory::import_old_memory(self);
        // Before the routines and the bots' actors read what it changes.
        projects::migrate(self);
        projects::unstamp_shared_memory(self);
        crate::agent::project_settings::migrate(self);
        self.routines.restore(&self.store)?;
        crate::market::turn_on_installed_once(&self.store)?;
        match crate::market::adopt_thread_skills(&self.store) {
            Ok(true) => crate::analytics::capture(
                self,
                crate::analytics::Event::StartupSkillAdoptionWriteFailed,
                serde_json::Map::new(),
            ),
            Ok(false) => {}
            Err(_) => tracing::warn!("couldn't read the skills list during startup adoption"),
        }
        for row in self.store.bots()? {
            if row.deleted {
                self.routines.disable_bot(&self.store, &row.config.id)?;
            } else if !row.config.is_group() {
                self.spawn_bot(row.config);
            }
        }
        for id in self.adoptions.sides() {
            if let Some(row) = self.store.bot(&id)?
                && !row.deleted
                && row.config.is_group_chat()
                && !self.has_actor(&id)
            {
                self.spawn_bot(row.config);
            }
        }
        crate::chat::work::ask_chat::expire(self);
        crate::chat::work::restore(self);
        crate::chat::messages::hand_on_queued(self, left_queued);
        crate::agent::fallback::resend::arm_all(self);
        crate::agent::fallback::watch_rests(self);
        crate::market::requests::watch_age(self);
        crate::chat::team::restart::restore(self);
        crate::chat::team::conclusion::restore(self);
        crate::chat::calls::rewatch(self);
        crate::routines::start(self);
        crate::workflows::start(self);
        // Once the bots' actors and the workflows are up: an approved action that runs now needs them.
        resume.run(self);
        crate::analytics::start(self);
        crate::agent::term::setups::start(self);
        Ok(())
    }

    pub(crate) fn spawn_bot(self: &Arc<Self>, cfg: BotConfig) {
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        let id = cfg.id.clone();
        self.runtime.locked().insert(id.clone(), Runtime::default());
        let handle = bot::spawn(self.clone(), cfg);
        let mut bots = self.bots.locked();
        if self.stopping.load(Ordering::SeqCst) {
            let _ = handle.tx.send(Cmd::Shutdown);
            return;
        }
        bots.insert(id, handle);
    }

    /// Stops every bot actor (and so every agent process), waiting briefly for them to exit.
    pub async fn shutdown(&self) {
        self.routines.stop().await;
        let handles: Vec<BotHandle> = {
            let mut bots = self.bots.locked();
            self.stopping.store(true, Ordering::SeqCst);
            bots.drain().map(|(_, h)| h).collect()
        };
        let tasks: Vec<_> = handles
            .into_iter()
            .map(|h| {
                let _ = h.tx.send(Cmd::Shutdown);
                h.task
            })
            .collect();
        if tokio::time::timeout(Duration::from_secs(5), futures::future::join_all(tasks)).await.is_err() {
            tracing::warn!("some bots didn't stop within 5 s");
        }
        self.dev_servers.shutdown().await;
        self.keep_awake.locked().set(false);
    }

    /// Whether `shutdown` began.
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// `bot_id`'s turn ended or stopped: the requests it sent in it and the computer it held are let go.
    pub fn end_turn(&self, bot_id: &str) {
        self.team.end_turn(bot_id);
        self.screen.release(bot_id);
        crate::remote_work::screen::turn_ended(self, bot_id);
    }

    /// Whether `bot_id`'s actor runs.
    pub fn has_actor(&self, bot_id: &str) -> bool {
        self.bots.locked().contains_key(bot_id)
    }

    pub(crate) fn thread_turn(&self, id: &str) -> Option<Arc<()>> {
        self.bots.locked().get(id).and_then(|handle| handle.thread_turn.locked().clone())
    }

    /// Stops `bot_id`'s actor, and so its agent process; its row and transcript stay.
    pub(crate) fn stop_actor(&self, bot_id: &str) {
        if let Some(handle) = self.bots.locked().remove(bot_id) {
            let _ = handle.tx.send(Cmd::Shutdown);
        }
    }

    /// A thread's actor is gone: what it was doing goes with it.
    pub(crate) fn forget_runtime(&self, bot_id: &str) {
        self.runtime.locked().remove(bot_id);
        self.update_keep_awake();
    }

    /// Hands `cmd` to `bot_id`'s actor; fails with [`ActorGone`] when it doesn't run (never started, or ended).
    pub fn send_cmd(&self, bot_id: &str, cmd: Cmd) -> Result<()> {
        let bots = self.bots.locked();
        let h = bots.get(bot_id).ok_or(ActorGone::Unknown)?;
        Ok(h.tx.send(cmd).map_err(|_| ActorGone::Stopped)?)
    }

    /// Stops `bot_id`: its turn, what it has queued, and the messages its chat already shows that haven't reached its
    /// actor yet.
    pub fn stop_bot(&self, bot_id: &str) -> Result<()> {
        self.send_cmd(bot_id, Cmd::Stop { seen: self.store.last_seq(bot_id) })
    }

    /// An actor for `bot_id` that ended by itself while still listed, as a crashed one is until it is taken out.
    #[cfg(test)]
    pub(crate) fn list_ended_actor(&self, bot_id: &str) {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(async {});
        let thread_turn = Arc::default();
        self.bots.locked().insert(bot_id.to_owned(), BotHandle { tx, task, thread_turn });
    }

    /// [`Self::send_cmd`], giving `cmd` back when `bot_id`'s actor doesn't run.
    pub(crate) fn offer_cmd(&self, bot_id: &str, cmd: Cmd) -> std::result::Result<(), Box<Cmd>> {
        match self.bots.locked().get(bot_id) {
            Some(h) => h.tx.send(cmd).map_err(|refused| Box::new(refused.0)),
            None => Err(Box::new(cmd)),
        }
    }

    // MARK: bots

    pub fn bot_name(&self, id: &str) -> String {
        self.store.bot(id).ok().flatten().map_or_else(|| "A deleted bot".into(), |b| b.config.name)
    }

    /// Marks what the user has seen as read. Nothing new there is a no-op (a waiting approval card stays counted
    /// until answered), so clients may call it whenever a chat is on screen. A thread bot's id marks that thread seen
    /// (`work::mark_seen`).
    pub fn mark_read(&self, id: &str) -> Result<()> {
        if crate::store::is_side_id(id) {
            return crate::chat::work::mark_seen(self, id);
        }
        let Some(row) = self.store.bot(id)? else { bail!("unknown bot") };
        if self.store.badge(id, row.read_rev).unseen() == 0 {
            return Ok(());
        }
        let _g = self.emit_lock.locked();
        self.store.mark_read(id)?;
        if let Some(v) = self.bot_value(id) {
            let _ = self.events.send(json!({"type": "bot", "rev": v["rev"], "bot": v}));
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn bot_value_for_test(&self, id: &str) -> Value {
        self.bot_value(id).unwrap_or(Value::Null)
    }

    /// Stands in for bot `id`'s actor: what is sent to it arrives on the returned receiver.
    #[cfg(test)]
    pub fn attach_bot_for_test(&self, id: &str) -> tokio::sync::mpsc::UnboundedReceiver<Cmd> {
        self.attach_bot_with_turn_for_test(id, Arc::default())
    }

    #[cfg(test)]
    pub(crate) fn attach_bot_with_turn_for_test(
        &self,
        id: &str,
        thread_turn: bot::ThreadTurn,
    ) -> tokio::sync::mpsc::UnboundedReceiver<Cmd> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.bots.locked().insert(id.into(), BotHandle { tx, task: tokio::spawn(async {}), thread_turn });
        rx
    }

    /// This hub, while it lives.
    pub(crate) fn me(&self) -> Option<Arc<Self>> {
        self.me.upgrade()
    }

    pub(crate) fn bot_value(&self, id: &str) -> Option<Value> {
        self.store.bot(id).ok().flatten().map(|r| self.bot_json(&r))
    }

    /// Tells open clients something with no rev (they read it again when they want it): kept in no catch-up.
    pub fn send_event(&self, event: Value) {
        let _ = self.events.send(event);
    }

    /// Saves a change that stamps its own rev and broadcasts the event `save` returns, in rev order.
    pub fn emit_change(&self, save: impl FnOnce() -> Result<Value>) -> Result<()> {
        let _g = self.emit_lock.locked();
        let _ = self.events.send(save()?);
        Ok(())
    }

    /// Bumps the bot's rev and broadcasts its current state. A thread bot isn't a bot to any client: its bot's state,
    /// which lists it, goes out instead.
    pub fn emit_bot(&self, id: &str) {
        let thread = crate::store::is_side_id(id);
        let owner = if thread { self.store.bot(id).ok().flatten().and_then(|b| b.config.thread_of) } else { None };
        let Some(id) = owner.as_deref().or((!thread).then_some(id)) else {
            return; // a thread bot that is gone
        };
        // A reading that lands while the bot goes out moves a ring it carries: it goes out again, at most twice more.
        for _ in 0..3 {
            let g = self.emit_lock.locked();
            let Some(v) = self.store.touch_bot(id).ok().and_then(|_| self.bot_value(id)) else { return };
            let _ = self.events.send(json!({"type": "bot", "rev": v["rev"], "bot": v}));
            drop(g);
            if !crate::chat::work::plan_ring::broadcast(self, id, &v["work"]) {
                return;
            }
        }
    }

    pub fn set_runtime(&self, id: &str, f: impl FnOnce(&mut Runtime)) {
        let (before, after) = {
            let mut map = self.runtime.locked();
            let rt = map.entry(id.to_owned()).or_default();
            let before = rt.clone();
            f(rt);
            if rt.started_at != before.started_at {
                rt.ended = None;
            }
            (before, rt.clone())
        };
        if before.status != after.status
            || before.activity != after.activity
            || before.lane != after.lane
            || before.fast_mode != after.fast_mode
            || before.agent_step != after.agent_step
            || before.background != after.background
            || before.pending_report != after.pending_report
        {
            self.emit_bot(id);
            // A group shows what its busy member is doing.
            for lane in [&before.lane, &after.lane].into_iter().flatten() {
                if lane.chat != id {
                    self.emit_bot(&lane.chat);
                }
            }
            self.update_keep_awake();
        }
        // Waiting on the user (a card, a choice, a sign-in) can last hours: it gives the computer back meanwhile, and
        // takes it again at its next computer call (`screen::lock`).
        if before.status != after.status && after.status == BotStatus::NeedsYou {
            self.screen.release(id);
        }
        if before.status != after.status && crate::store::is_group_chat_id(id) {
            // A group chat is its group's busy member: the group's Live Activity follows it.
            for lane in [&before.lane, &after.lane].into_iter().flatten() {
                if let Ok(Some(group)) = self.store.bot(&lane.chat) {
                    push::live_activity_update(self, &lane.chat, &self.group_runtime(&group.config));
                }
            }
        } else if before.status != after.status && crate::store::is_side_id(id) {
            // A thread's status is its bot's to what follows the bot from outside its chat.
            if let Some(owner) = self.store.bot(id).ok().flatten().and_then(|row| row.config.thread_of) {
                self.outside_changed(&owner);
            }
        } else if before.status != after.status {
            self.outside_changed(id);
            // A group's Live Activity follows its busy member.
            for lane in [&before.lane, &after.lane].into_iter().flatten().filter(|l| l.chat != id) {
                if let Ok(Some(group)) = self.store.bot(&lane.chat) {
                    push::live_activity_update(self, &lane.chat, &self.group_runtime(&group.config));
                }
            }
        }
    }

    pub fn runtime(&self, id: &str) -> Runtime {
        self.runtime.locked().get(id).cloned().unwrap_or_default()
    }

    /// `id`'s running turn ended, though its status shows it until its end is written down. Marked before anything it
    /// came to goes out ([`Runtime::turn_ended`]).
    pub fn mark_turn_ended(&self, id: &str) {
        if let Some(runtime) = self.runtime.locked().get_mut(id) {
            runtime.ended = runtime.started_at;
        }
    }

    /// The runtimes of the bots whose id `keep` picks, with their ids.
    pub fn runtimes(&self, keep: impl Fn(&str) -> bool) -> Vec<(String, Runtime)> {
        let map = self.runtime.locked();
        map.iter().filter(|(id, _)| keep(id)).map(|(id, rt)| (id.clone(), rt.clone())).collect()
    }

    /// The agent `cfg`'s bot runs on now: a fallback's while it answers (`Runtime::agent`).
    pub fn running_agent(&self, cfg: &BotConfig) -> String {
        self.runtime.locked().get(&cfg.id).map_or(cfg.backend.as_str(), |rt| rt.agent(cfg)).to_owned()
    }

    /// A bot's runtime as what shows it outside its chat reads it (a Live Activity, an ongoing notification): its
    /// chat's, with the status and start its work in the background gives it (`chat::work::outside`).
    pub fn outside_runtime(&self, cfg: &BotConfig) -> Runtime {
        let chat = self.runtime(&cfg.id);
        let (status, started_at) = crate::chat::work::outside(self, cfg, &chat);
        Runtime { status, started_at, ..chat }
    }

    /// `bot`'s chat or its box changed: its Live Activities hear how it stands now, when that is new to them. So
    /// one doesn't end while tasks work, and ends once the box is empty and the chat idle.
    pub fn outside_changed(&self, bot: &str) {
        let row = self.store.bot(bot).ok().flatten().filter(|row| !row.config.is_group() && !row.config.is_thread());
        let Some(row) = row else { return };
        let rt = self.outside_runtime(&row.config);
        let before = self.outside.locked().insert(bot.to_owned(), rt.status);
        if before.unwrap_or_default() != rt.status {
            push::live_activity_update(self, bot, &rt);
        }
    }

    pub(crate) fn update_keep_awake(&self) {
        let busy = self.runtime.locked().values().any(|r| r.status == BotStatus::Working || !r.background.is_empty());
        self.keep_awake
            .locked()
            .set(busy || self.routines.keeps_awake() || crate::workflows::Workflows::keeps_awake(&self.store));
    }

    // MARK: entries

    /// Persists and broadcasts a new transcript entry. A failed write is logged here
    /// (once) and yields `None`: the conversation goes on without that line.
    pub fn add_entry(&self, lane: &Lane, kind: EntryKind, turn: i64, data: &Value) -> Option<Entry> {
        let e = self.insert_entry(lane, kind, turn, data)?;
        self.order_on_message(&e);
        if e.waits_on_user() {
            self.cards_changed(&e.bot_id);
        }
        Some(e)
    }

    fn insert_entry(&self, lane: &Lane, kind: EntryKind, turn: i64, data: &Value) -> Option<Entry> {
        let _g = self.emit_lock.locked();
        match self.store.insert_entry(lane, kind, turn, data) {
            Ok(e) => {
                let _ = self.events.send(entry_event(&e));
                Some(e)
            }
            Err(error) => {
                tracing::error!(
                    error = format!("{error:#}"),
                    chat = lane.chat,
                    kind = kind.as_str(),
                    "couldn't save transcript entry"
                );
                None
            }
        }
    }

    pub(crate) fn emit_workflow(&self, body: Value) {
        let _guard = self.emit_lock.locked();
        let _ = self.events.send(body);
    }

    pub fn add_entry_once(
        &self,
        id: &str,
        lane: &Lane,
        kind: EntryKind,
        turn: i64,
        data: &Value,
    ) -> Result<(Entry, bool)> {
        let (entry, added) = {
            let _guard = self.emit_lock.locked();
            let (entry, added) = self.store.insert_entry_once(id, lane, kind, turn, data)?;
            if added {
                let _ = self.events.send(entry_event(&entry));
            }
            (entry, added)
        };
        if added {
            self.order_on_message(&entry);
        }
        Ok((entry, added))
    }

    pub(crate) fn add_entry_with_kv(
        &self,
        lane: &Lane,
        kind: EntryKind,
        turn: i64,
        data: &Value,
        kv: (&str, &str),
    ) -> Result<Entry> {
        let entry = {
            let _guard = self.emit_lock.locked();
            let entry = self.store.insert_entry_with_kv(lane, kind, turn, data, kv)?;
            let _ = self.events.send(entry_event(&entry));
            entry
        };
        self.order_on_message(&entry);
        Ok(entry)
    }

    /// Updates and broadcasts an entry; failures are logged here, like [`Self::add_entry`].
    pub fn set_entry(&self, id: &str, data: &Value) -> Option<Entry> {
        self.set_entry_turn(id, None, data)
    }

    /// Moves one of Codync's own actions (`Store::move_action`), its card with it, broadcasts the card and wakes the
    /// calls waiting on it. Whether it moved: not when its state was no longer `from`.
    pub fn move_action(&self, change: &crate::store::Move<'_>) -> Result<bool> {
        let (moved, card) = {
            let _g = self.emit_lock.locked();
            let (moved, card) = self.store.move_action(change)?;
            if let Some(card) = &card {
                let _ = self.events.send(entry_event(card));
            }
            (moved, card)
        };
        if let Some(card) = card {
            self.cards_changed(&card.bot_id);
        }
        if moved {
            self.actions.changed();
        }
        Ok(moved)
    }

    /// [`Self::set_entry`] that also moves the entry into `turn` when given.
    pub fn set_entry_turn(&self, id: &str, turn: Option<i64>, data: &Value) -> Option<Entry> {
        let old = self.store.entry(id);
        // A reply counts as a message once it's finished, which is an update; nothing else here is a new message.
        let finishes = data["final"] == true && old.as_ref().is_some_and(|old| old.data["final"] != true);
        let waited = old.is_some_and(|old| old.waits_on_user());
        let e = self.update_entry(id, turn, data)?;
        if finishes {
            self.order_on_message(&e);
        }
        if waited || e.waits_on_user() {
            self.cards_changed(&e.bot_id);
        }
        Some(e)
    }

    /// Updates entries, kv rows and durable rows in one write ([`Store::update_entries_kv`]) and broadcasts the entries;
    /// a failure (nothing written) is logged here, like [`Self::set_entry`].
    pub(crate) fn set_entries_with_kv(
        &self,
        entries: &[(String, Value)],
        delete: &[String],
        put: &[crate::store::Put],
    ) {
        let _g = self.emit_lock.locked();
        match self.store.update_entries_kv(entries, delete, &[], put) {
            Ok(updated) => {
                for e in &updated {
                    let _ = self.events.send(entry_event(e));
                }
            }
            Err(error) => tracing::error!(error = format!("{error:#}"), "couldn't update transcript entries"),
        }
    }

    /// A card in `chat` began or stopped waiting on the user: its bot's dot, count, task rows and Live Activity follow.
    fn cards_changed(&self, chat: &str) {
        self.emit_bot(chat);
        let owner = self.store.bot(chat).ok().flatten().and_then(|row| row.config.thread_of);
        self.outside_changed(owner.as_deref().unwrap_or(chat));
    }

    fn update_entry(&self, id: &str, turn: Option<i64>, data: &Value) -> Option<Entry> {
        let _g = self.emit_lock.locked();
        match self.store.update_entry_turn(id, turn, data) {
            Ok(e) => {
                if let Some(e) = &e {
                    let _ = self.events.send(entry_event(e));
                }
                e
            }
            Err(error) => {
                tracing::error!(error = format!("{error:#}"), entry = id, "couldn't update transcript entry");
                None
            }
        }
    }

    /// Takes back `bot`'s chat from entry `from_seq` of turn `from_turn` on (`Store::rewind_entries`) and broadcasts
    /// each entry, so every client drops them through the usual upsert. The entries taken back.
    pub fn rewind_entries(&self, bot: &str, from_seq: i64, from_turn: i64) -> Result<Vec<Entry>> {
        let rewound = {
            let _g = self.emit_lock.locked();
            let rewound = self.store.rewind_entries(bot, from_seq, from_turn)?;
            for e in &rewound {
                let _ = self.events.send(entry_event(e));
            }
            rewound
        };
        // A card it took no longer waits.
        self.cards_changed(bot);
        Ok(rewound)
    }

    /// Changes part of an entry and broadcasts it, reading and writing under the emission lock: an edit made
    /// meanwhile elsewhere (a reaction from another device) isn't written over. `edit` returns `false` to leave the
    /// entry as it is.
    pub fn edit_entry(&self, id: &str, edit: impl FnOnce(&mut Entry) -> Result<bool>) -> Result<Entry> {
        let (e, waited) = {
            let _g = self.emit_lock.locked();
            let mut e = self.store.entry(id).ok_or_else(|| anyhow!("unknown message"))?;
            let waited = e.waits_on_user();
            if !edit(&mut e)? {
                return Ok(e);
            }
            let e = self.store.update_entry(id, &e.data)?.ok_or_else(|| anyhow!("unknown message"))?;
            let _ = self.events.send(entry_event(&e));
            (e, waited)
        };
        if waited != e.waits_on_user() {
            self.cards_changed(&e.bot_id);
        }
        Ok(e)
    }

    /// Changes the usage under its lock, so a reading that lands meanwhile isn't written over, and
    /// tells the apps what they may see of it (`hub.usage` also holds the agents the user hides).
    pub fn update_usage(&self, change: impl FnOnce(&mut Usage)) {
        let mut usage = self.usage.locked();
        let before = usage.clone();
        change(&mut usage);
        if *usage == before {
            return;
        }
        let _ = self.events.send(json!({"type": "usage", "usage": usage.visible()}));
        // A thread's header ring reads the plan: the boxes whose rings moved go out again.
        crate::chat::work::plan_ring::resend_moved(self, usage);
    }

    // MARK: devices

    /// Tells open channels (and the ACL publisher) that devices or pairing offers changed.
    pub fn auth_changed(&self) {
        self.auth.send_modify(|g| *g += 1);
    }

    /// Removes an authorized device: its tickets go with it and its open channels close.
    pub fn revoke_device(&self, key: &str) -> Result<bool> {
        let removed = self.store.remove_device(key)?;
        if removed {
            tracing::info!(device = key, "device revoked");
            self.auth_changed();
        }
        Ok(removed)
    }

    pub fn phone_connected(&self) -> bool {
        self.phone_clients.load(Ordering::Relaxed) > 0
    }
}
