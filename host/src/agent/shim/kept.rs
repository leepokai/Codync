//! The agents a host left running in their shims, mid-turn or idle: a row per bot (`Durable` kind `actor`) says which
//! shim holds it and where its work stands. The actor writes it as its state changes, so the next host takes the agent
//! over however this one ended, a crash included; a clean stop writes it once more as it detaches. While something
//! ties the agent to this host (`Tie`), there is no row, and the next host stops the agent as one no row names.

use super::{Unavailable, dir, enabled};
use crate::LockExt;
use crate::agent::bot::SegKind;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::rounds::Cause;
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

/// A bot's agent its shim holds: mid-turn, or idle (`turn` `None`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<crate::agent::bot::SideTurn>,
    pub socket: PathBuf,
    /// The last line of the agent's the host handled, and recorded here: the shim is never told of a later one first.
    pub ack: u64,
    /// The row a host kept while it ran, so it crashed or was killed; else written as it stopped cleanly and detached.
    pub running: bool,
    /// The turn's `session/prompt`; none once it was answered, or in a turn no prompt began.
    pub prompt: Option<i64>,
    /// The turn the agent began by itself that holds this one, which ends as the agent says it does.
    pub own_turn: Option<crate::agent::bot::OwnTurn>,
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
    pub background: Vec<crate::hub::BackgroundTask>,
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
    const VERSION: u32 = 8;

    fn upgrade(from: u32, value: Value) -> Result<Value> {
        match from {
            // An older host's `agent.kept.<bot>` record: the same shape, unless it came from before the session's modes
            // and cards were kept, which the next host can't stand in for (the agent is stopped, its turn resumed).
            0 if ["modes", "cards", "background"].iter().all(|key| value.get(key).is_some()) => {
                let mut value = value;
                value["turn_entries"] = json!([]);
                value["turn_all_entries"] = json!([]);
                Ok(value)
            }
            // Version 1 wrote the actor row only at a clean stop, so none came from a crash.
            1 => {
                let mut value = value;
                value["running"] = json!(false);
                Ok(value)
            }
            // Version 2 held no limit notice back: it was in the reply already.
            2 => {
                let mut value = value;
                value["pending_limit_notice"] = Value::Null;
                value["last_chunk_unrecognized_limit"] = json!(false);
                Ok(value)
            }
            // Version 3 didn't keep the session's model.
            3 => {
                let mut value = value;
                value["model"] = Value::Null;
                Ok(value)
            }
            // Version 4 didn't keep the sandbox the agent started in: read as none, so an agent that needs one starts again.
            4 => {
                let mut value = value;
                value["under"] = Value::Null;
                Ok(value)
            }
            5 => Ok(value), // No earlier actor could keep a conversation delivery.
            // Version 6 named a side's turn by the request or reply it handled; its round says that now.
            6 => {
                let mut value = value;
                if let Some(side) = value["side"].as_object().cloned() {
                    let why = if side["delivery"].get("Request").is_some() { Cause::Question } else { Cause::Answers };
                    let kept = |key: &str| side.get(key).cloned().unwrap_or(Value::Null);
                    value["side"] = json!({
                        "why": why.word(), "page": kept("group"), "read": kept("read"), "carried": kept("carried"),
                        "row": kept("row"), "started": kept("started"),
                    });
                }
                Ok(value)
            }
            // Version 7 kept no agent in a turn it had begun by itself.
            7 => {
                let mut value = value;
                value["own_turn"] = Value::Null;
                Ok(value)
            }
            _ => crate::store::no_upgrade(Self::KIND, from),
        }
    }
}

#[cfg(test)]
impl Kept {
    /// The stored sample of this version, every field set, for tests elsewhere.
    pub(crate) fn sample() -> Self {
        serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v8.json")).expect("the sample reads")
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
    Adopted { idle: bool, crash: bool },
    /// It wasn't taken over: the agent was stopped and the turn resumed the old way, if at all.
    Failed(Unkept),
    /// This host stopped and didn't leave it running (`why`), mid-turn or idle (`idle`), with its thread's task still
    /// working or not (`task`): the agent stopped with the host.
    Stopped { why: Unkept, idle: bool, task: bool },
    /// Bots' agents run without shims on this host.
    Unavailable(Unavailable),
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
    /// A turn the next host wouldn't resume (a workflow step's, a call's opening).
    NotResumable,
    /// A group turn or a workflow step it answers.
    Request,
    /// A network rule's ceiling over the work an idle agent goes on with.
    Ceiling,
    Compaction,
    /// A turn the agent began by itself that the next host couldn't see to its end: the agent doesn't say when it ends,
    /// it joined a prompt that still runs or that failed, or it rests before the next towards a goal.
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
        props.insert("delivery".into(), side.why.as_str().into());
    }
    if let Some(backend) = backend {
        props.insert("backend".to_owned(), backend.into());
    }
    if let Some(error) = error {
        props.insert("error".to_owned(), error.into());
    }
    if let Keeping::Adopted { crash, .. } = keeping {
        props.insert("crash".to_owned(), crash.into());
    }
    if let Keeping::Stopped { task: true, .. } = keeping {
        props.insert("task".to_owned(), "working".into());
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
#[derive(Clone, Default)]
pub struct Adoptions {
    agents: Arc<Mutex<HashMap<String, Kept>>>,
    /// The conversation sides whose turn the last host left running, until each one's actor has it or let it go: the
    /// rounds they are in are taken up after that (`rounds::restore`).
    sides: watch::Sender<HashSet<String>>,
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
        let workflows = kept
            .iter()
            .flat_map(|(bot, k)| {
                k.background
                    .iter()
                    .filter(|task| task.kind == crate::hub::BackgroundKind::Workflow)
                    .map(move |task| (bot.as_str(), task.id.as_str()))
            })
            .collect();
        if let Err(e) = crate::workflows::native::recover(store, &workflows) {
            tracing::warn!(error = format!("{e:#}"), "could not close interrupted native runs");
        }
        let named: HashSet<PathBuf> = kept.values().map(|k| k.socket.clone()).collect();
        let sockets = codync_agent::shim::sockets(&dir());
        let orphans: Vec<PathBuf> = sockets.into_iter().filter(|socket| !named.contains(socket)).collect();
        clear(hub.clone(), orphans);
        self.sides.send_replace(kept.iter().filter(|(_, k)| k.side.is_some()).map(|(bot, _)| bot.clone()).collect());
        *self.agents.locked() = kept;
        let (unclaimed, hub) = (self.clone(), hub.clone());
        tokio::spawn(async move {
            tokio::time::sleep(UNCLAIMED).await;
            let left: Vec<(String, Kept)> = unclaimed.agents.locked().drain().collect();
            unclaimed.sides.send_replace(HashSet::new());
            for (bot, kept) in left {
                crate::workflows::native::finish(&hub, &bot, &kept.background, codync_agent::events::TaskEnd::Lost);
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
        self.agents.locked().remove(bot)
    }

    /// The conversation sides a turn was left running in: their actors, which otherwise start with their next turn,
    /// start with this host.
    pub(crate) fn sides(&self) -> Vec<String> {
        self.agents.locked().iter().filter(|(_, k)| k.side.is_some()).map(|(bot, _)| bot.clone()).collect()
    }

    /// `side`'s actor took its turn over or let it go, or no actor will.
    pub(crate) fn side_settled(&self, side: &str) {
        self.sides.send_modify(|sides| {
            sides.remove(side);
        });
    }

    /// Waits until each of those was ([`Self::side_settled`]).
    pub(crate) async fn sides_settled(&self) {
        self.sides.subscribe().wait_for(HashSet::is_empty).await.expect("the hub holds the sender");
    }

    /// `side`'s turn was left running, and its actor hasn't taken it over yet.
    #[cfg(test)]
    pub(crate) fn leave_side(&self, side: &str) {
        self.sides.send_modify(|sides| {
            sides.insert(side.to_owned());
        });
    }

    /// Whether something waits in [`Self::sides_settled`].
    #[cfg(test)]
    pub(crate) fn sides_awaited(&self) -> bool {
        self.sides.receiver_count() > 0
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
            own_turn: None,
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
        assert_eq!(read.cards, ["card-1"], "the cards to mark asked again");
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

    /// A row as each released version wrote it, every field set: it reads (upgraded where older), and the current
    /// version writes back the same.
    #[test]
    fn the_stored_sample_of_every_version_reads_back_whole() {
        let stored = |sample: &str| serde_json::from_str::<Value>(sample).unwrap();
        let v1 = stored(include_str!("../../../tests/fixtures/durable/actor/v1.json"));
        let upgrade = |from: u32, value| -> Kept {
            serde_json::from_value((from..Kept::VERSION).fold(value, |v, n| Kept::upgrade(n, v).unwrap())).unwrap()
        };
        let upgraded = upgrade(1, v1);
        assert!(!upgraded.running, "v1 rows came from a clean stop");
        assert_eq!(upgraded.cards, ["card-1"]);

        let v2 = stored(include_str!("../../../tests/fixtures/durable/actor/v2.json"));
        let upgraded = upgrade(2, v2);
        assert!(upgraded.running && upgraded.pending_limit_notice.is_none() && !upgraded.last_chunk_unrecognized_limit);

        let v3 = stored(include_str!("../../../tests/fixtures/durable/actor/v3.json"));
        let upgraded = upgrade(3, v3);
        assert!(upgraded.pending_limit_notice.is_some() && upgraded.model.is_none());

        let v4 = stored(include_str!("../../../tests/fixtures/durable/actor/v4.json"));
        let upgraded = upgrade(4, v4);
        assert!(upgraded.under.is_none() && upgraded.model.is_some());

        let v5 = stored(include_str!("../../../tests/fixtures/durable/actor/v5.json"));
        let upgraded = upgrade(5, v5);
        assert!(upgraded.under.is_some() && upgraded.side.is_none());

        let v6 = stored(include_str!("../../../tests/fixtures/durable/actor/v6.json"));
        let side = upgrade(6, v6).side.expect("a side's turn");
        assert_eq!((side.why.as_str(), side.page.as_str()), ("question", "talk"));

        let v7 = stored(include_str!("../../../tests/fixtures/durable/actor/v7.json"));
        let upgraded = upgrade(7, v7);
        assert!(upgraded.own_turn.is_none() && upgraded.prompt.is_some());

        let sample = stored(include_str!("../../../tests/fixtures/durable/actor/v8.json"));
        let read: Kept = serde_json::from_value(sample.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), sample);
        let unset = sample.as_object().unwrap().iter().filter(|(_, v)| v.is_null() || *v == &json!([])).count();
        assert_eq!(unset, 0, "the sample sets every field");
    }

    #[test]
    fn an_older_hosts_record_reads_unless_it_lacks_what_cant_be_stood_in_for() {
        let store = Store::open(Path::new(":memory:")).expect("a store");
        let mut old = serde_json::to_value(kept(Some("work"))).unwrap();
        // The released hosts' records came without the turn's own state.
        for added in ["turn_text", "turn_entries", "turn_all_entries", "turn_call"] {
            old.as_object_mut().unwrap().remove(added);
        }
        let import = |value: &Value| {
            store.kv_set("agent.kept.b", &value.to_string()).unwrap();
            store.take_over().unwrap();
            store.get::<Kept>("b")
        };
        assert_eq!(import(&old).unwrap().unwrap().cards, ["card-1"]);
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
