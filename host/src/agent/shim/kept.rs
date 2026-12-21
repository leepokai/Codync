//! The agents a host left running in their shims, mid-turn or idle: a row per bot (`Durable` kind `actor`) says which
//! shim holds it and where its work stands. The actor writes it as its state changes, so the next host takes the agent
//! over however this one ended, a crash included; a clean stop writes it once more as it detaches. While something
//! ties the agent to this host (`Tie`), there is no row, and the next host stops the agent as one no row names.

use super::{Unavailable, dir, enabled};
use crate::LockExt;
use crate::agent::bot::SegKind;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{Durable, Reason, Store};
use anyhow::Result;
use codync_agent::shim::Left;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::watch;

/// A record left for a bot whose actor never starts to take it (deleted meanwhile) is let go after this.
const UNCLAIMED: Duration = Duration::from_mins(2);

/// A bot's agent its shim holds: mid-turn, or idle (`prompt` and `turn` `None`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<crate::agent::bot::SideTurn>,
    pub socket: PathBuf,
    /// The last line of the agent's the host handled, and recorded here: the shim is never told of a later one first.
    pub ack: u64,
    /// The row a host kept while it ran, so it crashed or was killed; else written as it stopped cleanly and detached.
    pub running: bool,
    /// The turn's `session/prompt`.
    pub prompt: Option<i64>,
    /// The turn's number in its chat (messages queued meanwhile hold the ones after it).
    pub turn: Option<i64>,
    /// The turn's session; an idle agent's, the bot's own session.
    pub session: String,
    pub backend: String,
    /// The login profile the agent runs on (`login_profiles::Running`), held again by the host that takes it over.
    pub profile: Option<String>,
    pub command: String,
    /// The sandbox the agent started in, its folders and its servers' token (`sandbox::started_under`); none outside it
    /// with the computer's own token.
    pub under: Option<String>,
    /// The agent's `initialize` answer.
    pub init: Value,
    /// What the turn had shown so far, for what the agent says next to land on it: its tool calls' entries by call
    /// id, its plan's entry, the messages it sent, its last text, the text it was streaming, and the user's message it
    /// answers.
    pub tools: HashMap<String, String>,
    pub plan_entry: Option<String>,
    pub sent: Vec<String>,
    pub last_text: Option<String>,
    /// The text entries the attempt streamed this turn, oldest first (`Actor::turn_notes`): a takeover quotes the
    /// last of them.
    pub turn_notes: Vec<String>,
    /// The opening of what the agent streamed this turn (`Actor::agent_text`): a limit notice there makes the turn's
    /// refusal a usage limit, also once this turn is taken over.
    pub agent_text: String,
    /// An Antigravity `"\n⚠ <limit>\n"` chunk held until the turn ends (`Actor::pending_limit_notice`), preserved
    /// across a host handover so a trailing `end_turn` still triggers fallback (or more content flushes it).
    pub pending_limit_notice: Option<codync_agent::acp::refusal::LimitNotice>,
    /// Whether the latest content chunk was an unrecognized Antigravity `"\n⚠ <quota/limit>\n"` notice
    /// (`Actor::last_chunk_unrecognized_limit`), preserved across a host handover for `turn_finished` analytics.
    pub last_chunk_unrecognized_limit: bool,
    pub seg: Option<OpenSeg>,
    pub message: Option<String>,
    /// The user's words the turn answers, for its memory notes (`Actor::turn_text`); the messages it answers, all the
    /// entries it started with, and the voice call it answers.
    pub turn_text: Option<String>,
    pub turn_entries: Vec<String>,
    pub turn_all_entries: Vec<String>,
    pub turn_call: Option<String>,
    /// Codync's MCP servers the session knows by another name (`codync_agent::mcp_names`).
    pub renamed: Option<codync_agent::mcp_names::Renamed>,
    /// What the agent reported running in the background (a command, a monitor), which it still runs.
    pub background: Vec<crate::hub::TrackedBackgroundTask>,
    // Older hosts can write version 5 without independent reply tracking.
    #[serde(default)]
    pub independent_turns: HashSet<(Option<String>, String)>,
    pub pending_report: Option<crate::chat::work::PendingReport>,
    /// The session's modes as the agent listed them, whether the bot's mode was set on it, and its Fast mode option:
    /// the agent lists them only as a session opens, so the next host holds them as this one did.
    pub modes: Option<codync_agent::modes::Modes>,
    pub mode_set: bool,
    /// The bot's mode `mode_set` was true of: a bot the next host starts in another mode (a change that didn't reach
    /// this actor, `chat::work::align_threads`) gets that one set on the session before its next turn.
    pub bot_mode: Option<String>,
    pub fast_option: Option<Value>,
    /// The model the session was on, as the agent listed it: what a provider's refusal is told apart by.
    pub model: Option<String>,
    /// The cards the agent's own requests left waiting (permission requests, questions): the next host keeps them open,
    /// and the shim's requests, sent again, come back to them (`agent::bot::kept_cards`).
    pub cards: Vec<String>,
}

impl Durable for Kept {
    const KIND: &'static str = "actor";
    const VERSION: u32 = 6;

    fn upgrade(from: u32, value: Value) -> Result<Value> {
        match (from, value) {
            // An older host's `agent.kept.<bot>` record: the same shape, unless it came from before the session's modes
            // and cards were kept, which the next host can't stand in for (the agent is stopped, its turn resumed).
            (0, Value::Object(mut row)) if row.contains_key("modes") && row.contains_key("cards") => {
                row.insert("turn_entries".into(), json!([]));
                row.insert("turn_all_entries".into(), json!([]));
                row.entry("background").or_insert_with(|| json!([]));
                Ok(Value::Object(row))
            }
            // Version 1 wrote the actor row only at a clean stop, so none came from a crash.
            (1, Value::Object(mut row)) => {
                row.insert("running".into(), json!(false));
                row.entry("independent_turns").or_insert_with(|| json!([]));
                row.entry("pending_report").or_insert(Value::Null);
                Ok(Value::Object(row))
            }
            // Version 2 held no limit notice back: it was in the reply already.
            (2, Value::Object(mut row)) => {
                row.entry("independent_turns").or_insert_with(|| json!([]));
                row.entry("pending_report").or_insert(Value::Null);
                row.insert("pending_limit_notice".into(), Value::Null);
                row.insert("last_chunk_unrecognized_limit".into(), json!(false));
                Ok(Value::Object(row))
            }
            // Version 3 didn't keep the session's model.
            (3, Value::Object(mut row)) => {
                row.insert("model".into(), Value::Null);
                Ok(Value::Object(row))
            }
            // Version 4 didn't record launch isolation: an agent that needs it starts again.
            (4, Value::Object(mut row)) => {
                row.insert("under".into(), Value::Null);
                Ok(Value::Object(row))
            }
            (5, value) => Ok(value), // No earlier actor could keep a conversation delivery.
            (from, _) => crate::store::no_upgrade(Self::KIND, from),
        }
    }
}

/// The text or thought the agent was streaming into an entry, which its next chunk goes on.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct OpenSeg {
    pub kind: SegKind,
    pub entry: String,
    pub text: String,
}

/// How a kept agent went, for analytics (`turn_kept`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Keeping {
    /// This host stopped and left the agent running (`idle`: no turn ran).
    Left { idle: bool },
    /// This host took it over; `crash`: from a host that didn't stop cleanly.
    Adopted { idle: bool, crash: bool, replay: ReplayRecovery },
    /// It wasn't taken over: the agent was stopped and the turn resumed the old way, if at all.
    Failed(Unkept),
    /// This host stopped and didn't leave it running (`why`), mid-turn or idle (`idle`), with its thread's task still
    /// working or not (`task`): the agent stopped with the host.
    Stopped { why: Unkept, idle: bool, task: bool },
    /// Bots' agents run without shims on this host.
    Unavailable(Unavailable),
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ReplayRecovery {
    pub reply_finished_before_queued_send: bool,
    pub task_dispatch_deferred_by_replay: bool,
    pub buffered_live_reply_preserved: bool,
}

/// Why a kept turn wasn't taken over.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unkept {
    /// The bot runs another agent now.
    AgentChanged,
    /// No turn is marked in flight for it.
    NoMark,
    /// Its shim didn't answer, or its agent was gone.
    ShimGone,
    /// No actor took it in time (the bot was deleted meanwhile).
    Unclaimed,
    /// The bot's actor resumes no turn.
    NotResumed,
    /// The host couldn't save the record as it stopped.
    NotSaved,
    /// The record couldn't be read.
    Unreadable,
    /// The host stopped while the agent ran without a shim (one didn't start), so the agent stopped with it.
    Unshimmed,
    /// A plan thread's agent: it runs only as this host starts it, in the OS sandbox (one an older host kept may not
    /// have been).
    PlanThread,
    /// The user lowered this computer's own access row since, which holds its turn.
    RowLowered,
    /// The host stopped while something tied the agent to it, so the agent stopped with it.
    Tied(Tie),
}

/// What tied an agent to the host that stopped, so it stopped with that host instead of staying in its shim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tie {
    /// A cloud computer's keeper grants, which end with the host.
    Grants,
    /// A turn the next host wouldn't resume (a group's, a workflow step's, one under a network rule's ceiling).
    NotResumable,
    /// A group turn or a workflow step it answers.
    Request,
    /// A network rule's ceiling over the work an idle agent goes on with.
    Ceiling,
    Compaction,
    /// A turn the agent began by itself, which no prompt answer ends.
    AgentTurn,
    /// A steer whose answer the turn's end waits for.
    Steer,
    /// A stop the agent hasn't answered yet (mid-turn: one the user asked for, which the next host would forget).
    Cancel,
    /// A switch or restart it is due for (another agent, model or folder, a stale process, a spent session).
    Restart,
    /// A session it is opening, or a turn whose prompt hasn't gone out yet.
    Opening,
    /// Its session isn't open in it.
    NoSession,
    /// A thread's agent whose task ended: the next host takes up no thread without one.
    NoTask,
    /// The shim refused to let it go, or its answer arrived as it detached.
    Detach,
    /// A plan thread's agent in the OS sandbox: the next host can't tell it was, nor put back what it changed in the
    /// locked files (Linux).
    Sandbox,
    /// Its bot's network is limited: the proxy it goes out through (`sandbox::Proxy`) ends with the host.
    Network,
}

impl Tie {
    fn name(self) -> &'static str {
        match self {
            Self::Grants => "grants",
            Self::NotResumable => "not_resumable",
            Self::Request => "request",
            Self::Ceiling => "ceiling",
            Self::Compaction => "compaction",
            Self::AgentTurn => "agent_turn",
            Self::Steer => "steer",
            Self::Cancel => "cancel",
            Self::Restart => "restart",
            Self::Opening => "opening",
            Self::NoSession => "no_session",
            Self::NoTask => "no_task",
            Self::Detach => "detach",
            Self::Sandbox => "sandbox",
            Self::Network => "network",
        }
    }
}

/// Reports `keeping` for a turn on `backend`.
pub(crate) fn report(hub: &Hub, keeping: Keeping, backend: Option<&str>) {
    report_turn(hub, keeping, backend, None);
}

pub(crate) fn report_turn(
    hub: &Hub,
    keeping: Keeping,
    backend: Option<&str>,
    side: Option<&crate::agent::bot::SideTurn>,
) {
    let idle = matches!(
        keeping,
        Keeping::Left { idle: true } | Keeping::Adopted { idle: true, .. } | Keeping::Stopped { idle: true, .. }
    );
    let (outcome, error) = match keeping {
        Keeping::Left { .. } => ("left", None),
        Keeping::Adopted { .. } => ("adopted", None),
        Keeping::Failed(why) | Keeping::Stopped { why, .. } => ("failed", Some(why.name())),
        Keeping::Unavailable(Unavailable::NoCopy) => ("unavailable", Some("no_copy")),
        Keeping::Unavailable(Unavailable::NoStart) => ("unavailable", Some("no_start")),
    };
    let mut props = Map::from_iter([("outcome".to_owned(), outcome.into()), ("idle".to_owned(), idle.into())]);
    if let Some(side) = side {
        use crate::agent::bot::Delivery;
        let kind = match side.delivery {
            Delivery::Request(_) => "request",
            Delivery::Reply(_) => "reply",
        };
        props.insert("delivery".into(), kind.into());
    }
    if let Some(backend) = backend {
        props.insert("backend".to_owned(), backend.into());
    }
    if let Some(error) = error {
        props.insert("error".to_owned(), error.into());
    }
    if let Keeping::Stopped { task: true, .. } = keeping {
        props.insert("task".to_owned(), "working".into());
    }
    if let Keeping::Adopted { idle, crash, replay } = keeping {
        props.insert("crash".to_owned(), crash.into());
        for (key, recovered) in [
            ("reply_finished_before_queued_send", idle && replay.reply_finished_before_queued_send),
            ("task_dispatch_deferred_by_replay", replay.task_dispatch_deferred_by_replay),
            ("buffered_live_reply_preserved", replay.buffered_live_reply_preserved),
        ] {
            if recovered {
                props.insert(key.to_owned(), true.into());
            }
        }
    }
    analytics::capture(hub, Event::TurnKept, props);
}

impl Unkept {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::AgentChanged => "agent_changed",
            Self::NoMark => "no_mark",
            Self::ShimGone => "shim_gone",
            Self::Unclaimed => "unclaimed",
            Self::NotResumed => "not_resumed",
            Self::NotSaved => "not_saved",
            Self::Unreadable => "unreadable",
            Self::Unshimmed => "unshimmed",
            Self::PlanThread => "plan_thread",
            Self::RowLowered => "row_lowered",
            Self::Tied(tie) => tie.name(),
        }
    }
}

/// Saves `kept` for `bot`'s next actor.
pub(crate) fn save(store: &Store, bot: &str, kept: &Kept) -> Result<()> {
    store.put(bot, Some(kept))
}

/// The turns the last host left running, until each bot's actor takes its own.
#[derive(Clone)]
pub struct Adoptions {
    agents: Arc<Mutex<HashMap<String, Kept>>>,
    deliveries: Arc<Mutex<HashMap<crate::agent::bot::Delivery, String>>>,
    ready: watch::Sender<bool>,
}

impl Default for Adoptions {
    fn default() -> Self {
        Self { agents: Arc::default(), deliveries: Arc::default(), ready: watch::channel(false).0 }
    }
}

impl Adoptions {
    /// Reads the records the last host left before any actor starts, and has every agent none of them names stopped
    /// before any new one starts ([`cleared`]): a turn resumed the old way never meets an agent still on it.
    pub fn restore(&self, hub: &Arc<Hub>) {
        let store = &hub.store;
        let mut kept = HashMap::new();
        for bot in store.keys::<Kept>() {
            match store.get::<Kept>(&bot) {
                Ok(Some(record)) if enabled() => {
                    kept.insert(bot, record);
                }
                Ok(read) => {
                    report(hub, Keeping::Failed(Unkept::NotResumed), read.as_ref().map(|k| k.backend.as_str()));
                    forget(store, &bot);
                }
                Err(failed) => {
                    analytics::handoff_restore_failed(hub, &failed);
                    report(hub, Keeping::Failed(Unkept::Unreadable), None);
                    // A newer host's row stays for it; its agent is stopped below like any no row names.
                    if failed.reason != Reason::Newer {
                        forget(store, &bot);
                    }
                }
            }
        }
        let named: HashSet<PathBuf> = kept.values().map(|k| k.socket.clone()).collect();
        let sockets = codync_agent::shim::sockets(&dir());
        let orphans: Vec<PathBuf> = sockets.into_iter().filter(|socket| !named.contains(socket)).collect();
        clear(hub.clone(), orphans);
        *self.agents.locked() = kept;
        let (unclaimed, hub) = (self.clone(), hub.clone());
        tokio::spawn(async move {
            tokio::time::sleep(UNCLAIMED).await;
            let left: Vec<(String, Kept)> = unclaimed.agents.locked().drain().collect();
            for (bot, kept) in left {
                forget(&hub.store, &bot);
                report(&hub, Keeping::Failed(Unkept::Unclaimed), Some(&kept.backend));
                // Its calls and requests end with the agent.
                crate::actions::turn_ended(&hub, &bot, true);
                crate::agent::bot::expire_kept_cards(&hub, &kept.cards);
                stop(&hub, &kept).await;
            }
        });
    }

    /// The cards the kept agents' requests wait on, which stay open at start (`Store::expire_pending_but`).
    pub fn cards(&self) -> HashSet<String> {
        self.agents.locked().values().flat_map(|kept| kept.cards.iter().cloned()).collect()
    }

    /// `bot`'s kept turn, once. Its row stays until the actor writes its own over it, or lets the agent go: a host that
    /// crashes meanwhile leaves it to the next.
    pub(crate) fn take(&self, bot: &str) -> Option<Kept> {
        let kept = self.agents.locked().remove(bot)?;
        if let Some(side) = &kept.side {
            self.deliveries.locked().insert(side.delivery.clone(), bot.to_owned());
        }
        Some(kept)
    }

    /// Side actors normally start lazily. Only the ones with a live delivery need to start with this host.
    pub(crate) fn sides(&self) -> Vec<String> {
        self.agents.locked().iter().filter(|(_, k)| k.side.is_some()).map(|(bot, _)| bot.clone()).collect()
    }

    pub(crate) fn recipient(&self, delivery: &crate::agent::bot::Delivery) -> Option<String> {
        self.deliveries.locked().get(delivery).cloned()
    }

    pub(crate) fn requests_ready(&self) {
        self.deliveries.locked().clear();
        self.ready.send_replace(true);
    }

    pub(crate) async fn wait_for_requests(&self) {
        self.ready.subscribe().wait_for(|ready| *ready).await.expect("the hub holds the sender");
    }
}

/// Whether an agent in a shim still holds `bot`'s work: the one the last host left, until this one takes it over, or
/// this host's own.
pub(crate) fn left_running(store: &Store, bot: &str) -> bool {
    store.has::<Kept>(bot)
}

pub(crate) fn forget(store: &Store, bot: &str) {
    if let Err(error) = store.put::<Kept>(bot, None) {
        tracing::warn!(error = format!("{error:#}"), "couldn't clear a kept turn's record");
    }
}

/// Stops the agent `kept` names, and waits until it is gone.
pub(crate) async fn stop(hub: &Hub, kept: &Kept) {
    end(hub, &kept.socket).await;
}

/// Open until the agents the last host left, and nobody takes over, are gone; its sender is never used.
static CLEARING: OnceLock<watch::Receiver<()>> = OnceLock::new();

/// Stops the agents behind `sockets` in the background: the host answers its apps meanwhile, and only [`cleared`] waits.
fn clear(hub: Arc<Hub>, sockets: Vec<PathBuf>) {
    let (clearing, gone) = watch::channel(());
    let _ = CLEARING.set(gone);
    tokio::spawn(async move {
        futures::future::join_all(sockets.iter().map(|socket| end(&hub, socket))).await;
        // Dropped on every way out, a panic's too: that is what `cleared` waits for.
        drop(clearing);
    });
}

/// Waits until nothing the last host left can still work in a session or a folder a new agent takes.
/// ponytail: every bot waits for the slowest one's; per bot once the actor's row names its socket (host-handoff-state).
pub(crate) async fn cleared() {
    if let Some(mut gone) = CLEARING.get().cloned() {
        let _ = gone.changed().await;
    }
}

/// Stops the agent behind `socket`, and reports one that had outlived its shim.
async fn end(hub: &Hub, socket: &Path) {
    report_left(hub, codync_agent::shim::kill(socket).await);
}

fn report_left(hub: &Hub, left: Left) {
    if left.found == 0 {
        return;
    }
    tracing::warn!(found = left.found, running = left.running, "stopped an agent that had outlived its shim");
    let outcome = if left.running == 0 { "stopped" } else { "failed" };
    let props = Map::from_iter([("count".to_owned(), left.found.into()), ("outcome".to_owned(), outcome.into())]);
    analytics::capture(hub, Event::OrphanAgentsStopped, props);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(profile: Option<&str>) -> Kept {
        Kept {
            side: None,
            socket: PathBuf::from("/tmp/shim.sock"),
            ack: 3,
            running: false,
            prompt: Some(7),
            turn: Some(2),
            session: "s".into(),
            backend: "claude".into(),
            profile: profile.map(str::to_owned),
            command: "claude-agent-acp".into(),
            under: None,
            init: json!({}),
            tools: HashMap::new(),
            plan_entry: None,
            sent: Vec::new(),
            last_text: None,
            turn_notes: Vec::new(),
            agent_text: String::new(),
            pending_limit_notice: None,
            last_chunk_unrecognized_limit: false,
            seg: None,
            message: None,
            turn_text: None,
            turn_entries: Vec::new(),
            turn_all_entries: Vec::new(),
            turn_call: None,
            renamed: None,
            background: Vec::new(),
            independent_turns: HashSet::new(),
            pending_report: None,
            modes: None,
            mode_set: false,
            bot_mode: None,
            fast_option: None,
            model: None,
            cards: vec!["card-1".into()],
        }
    }

    #[test]
    fn the_login_profile_survives_the_record() {
        let saved = serde_json::to_string(&kept(Some("work"))).unwrap();
        let read: Kept = serde_json::from_str(&saved).unwrap();
        assert_eq!(read.profile.as_deref(), Some("work"));
        assert_eq!(read.cards, ["card-1"], "the cards that stay open");
    }

    #[test]
    fn pending_limit_notice_and_unrecognized_flag_survive_the_record() {
        let mut row = kept(None);
        row.pending_limit_notice = codync_agent::acp::refusal::antigravity_limit_chunk(
            "antigravity",
            None,
            "\n⚠ Individual quota reached. Resets in 3h50m12s.\n",
        );
        row.last_chunk_unrecognized_limit = true;
        let saved = serde_json::to_string(&row).unwrap();
        let read: Kept = serde_json::from_str(&saved).unwrap();
        assert_eq!(read.pending_limit_notice, row.pending_limit_notice);
        assert!(read.last_chunk_unrecognized_limit);
    }

    fn read_sample(from: u32, row: Value) -> Kept {
        serde_json::from_value((from..Kept::VERSION).fold(row, |row, version| Kept::upgrade(version, row).unwrap()))
            .unwrap()
    }

    /// A row from each schema version reads back whole, upgrading only the fields it didn't yet hold.
    #[test]
    fn the_stored_sample_of_every_version_reads_back_whole() {
        let stored = |sample: &str| serde_json::from_str::<Value>(sample).unwrap();
        let mut v1 = stored(include_str!("../../../tests/fixtures/durable/actor/v1.json"));
        let read = read_sample(1, v1.clone());
        assert!(!read.running, "v1 rows came from a clean stop");
        assert!(read.independent_turns.is_empty());
        assert!(read.pending_report.is_none());
        v1["running"] = json!(false);
        v1["independent_turns"] = json!([]);
        v1["pending_report"] = Value::Null;
        v1["pending_limit_notice"] = Value::Null;
        v1["last_chunk_unrecognized_limit"] = json!(false);
        v1["model"] = Value::Null;
        v1["under"] = Value::Null;
        assert_eq!(serde_json::to_value(&read).unwrap(), v1);

        let v2 = stored(include_str!("../../../tests/fixtures/durable/actor/v2.json"));
        let v3 = stored(include_str!("../../../tests/fixtures/durable/actor/v3.json"));
        let v4 = stored(include_str!("../../../tests/fixtures/durable/actor/v4.json"));
        let v5 = stored(include_str!("../../../tests/fixtures/durable/actor/v5.json"));
        let v6 = stored(include_str!("../../../tests/fixtures/durable/actor/v6.json"));
        let unset = v6.as_object().unwrap().values().filter(|v| v.is_null() || *v == &json!([])).count();
        assert_eq!(unset, 0, "the current sample sets every field");

        // The report's deadline uses this process's monotonic clock and can round to a nearby millisecond.
        let due = crate::store::now_ms() + 60_000;
        for (version, mut sample) in [(2, v2), (3, v3), (4, v4), (5, v5), (6, v6)] {
            assert!(sample["pending_report"]["due"].is_i64(), "a Unix millisecond deadline");
            sample["pending_report"]["due"] = due.into();
            let read = read_sample(version, sample.clone());
            assert_eq!(read.side.is_some(), version == 6);
            let mut written = serde_json::to_value(&read).unwrap();
            let written_due = written["pending_report"]["due"].as_i64().unwrap();
            assert!(written_due.abs_diff(due) <= 1_000, "the report still has its deadline");
            written["pending_report"]["due"] = due.into();
            if version == 2 {
                sample["pending_limit_notice"] = Value::Null;
                sample["last_chunk_unrecognized_limit"] = json!(false);
            }
            if version < 4 {
                sample["model"] = Value::Null;
            }
            if version < 5 {
                sample["under"] = Value::Null;
            }
            assert_eq!(written, sample, "actor row version {version}");
        }
    }

    #[test]
    fn upstream_rows_without_reply_tracking_still_read() {
        for (version, sample) in [
            (2, include_str!("../../../tests/fixtures/durable/actor/v2.json")),
            (3, include_str!("../../../tests/fixtures/durable/actor/v3.json")),
            (4, include_str!("../../../tests/fixtures/durable/actor/v4.json")),
            (5, include_str!("../../../tests/fixtures/durable/actor/v5.json")),
            (6, include_str!("../../../tests/fixtures/durable/actor/v6.json")),
        ] {
            let mut row: Value = serde_json::from_str(sample).unwrap();
            let fields = row.as_object_mut().unwrap();
            fields.remove("independent_turns");
            fields.remove("pending_report");
            let read = read_sample(version, row);
            assert!(read.running);
            assert!(read.independent_turns.is_empty());
            assert!(read.pending_report.is_none());
            assert_eq!(read.pending_limit_notice.is_some(), version >= 3);
            assert_eq!(read.last_chunk_unrecognized_limit, version >= 3);
            assert_eq!(read.model.as_deref(), (version >= 4).then_some("gateway/glm-5"));
            assert_eq!(read.under.as_deref(), (version >= 5).then_some("bot false [\"/home/me/app\"]"));
            assert_eq!(read.side.is_some(), version == 6);
        }
    }

    #[test]
    fn an_older_hosts_record_reads_unless_it_lacks_what_cant_be_stood_in_for() {
        let store = Store::open(Path::new(":memory:")).expect("a store");
        let mut old = serde_json::to_value(kept(Some("work"))).unwrap();
        // Earlier records lacked the turn's own state; the oldest also lacked background state.
        for added in [
            "turn_text",
            "turn_entries",
            "turn_all_entries",
            "turn_call",
            "background",
            "independent_turns",
            "pending_report",
            "pending_limit_notice",
            "last_chunk_unrecognized_limit",
            "model",
            "under",
        ] {
            old.as_object_mut().unwrap().remove(added);
        }
        let import = |value: &Value| {
            store.kv_set("agent.kept.b", &value.to_string()).unwrap();
            store.import_kv().unwrap();
            store.get::<Kept>("b")
        };
        let read = import(&old).unwrap().unwrap();
        assert_eq!((read.prompt, read.turn), (Some(7), Some(2)));
        assert_eq!(read.cards, ["card-1"]);
        assert_eq!(read.background, Vec::new());
        assert!(read.independent_turns.is_empty());
        assert!(read.pending_report.is_none());
        assert!(read.model.is_none());
        assert!(read.under.is_none());
        old.as_object_mut().unwrap().remove("modes");
        let failed = import(&old).expect_err("from before the modes were kept");
        assert_eq!((failed.version, failed.reason), (Some(0), Reason::Upgrade));
    }

    #[tokio::test]
    async fn only_an_agent_that_outlived_its_shim_is_reported() {
        let dir = std::env::temp_dir().join(format!("kept-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let identity = crate::remote::identity::Identity::load_or_create(&dir).expect("an identity");
        let store = Store::open(Path::new(":memory:")).expect("a store");
        let hub = Hub::new(store, "kept-unit".into(), identity, "test".into(), 0);
        for (found, running) in [(0, 0), (2, 0), (1, 1)] {
            report_left(&hub, Left { found, running });
        }
        let sent = analytics::tests::drained(&hub);
        let orphans = sent.iter().filter(|event| event["event"] == "orphan_agents_stopped");
        let said: Vec<_> = orphans.map(|e| (&e["properties"]["count"], &e["properties"]["outcome"])).collect();
        assert_eq!(said, [(&json!(2), &json!("stopped")), (&json!(1), &json!("failed"))]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
