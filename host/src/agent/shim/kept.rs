//! The agents a host left running in their shims as it stopped, mid-turn or idle: a record per bot says which shim
//! holds it, until the next host's actor for that bot takes it over.

use super::{Unavailable, dir, enabled};
use crate::LockExt;
use crate::agent::bot::SegKind;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::Store;
use anyhow::Result;
use codync_agent::shim::Left;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::watch;

/// A record left for a bot whose actor never starts to take it (deleted meanwhile) is let go after this.
const UNCLAIMED: Duration = Duration::from_mins(2);
const RECORD: &str = "agent.kept.";

/// A bot's agent the host left running in its shim as it stopped: mid-turn, or idle (`prompt` and `turn` `None`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Kept {
    pub socket: PathBuf,
    /// The last line of the agent's the host handled.
    pub ack: u64,
    /// The turn's `session/prompt`.
    pub prompt: Option<i64>,
    /// The turn's number in its chat (messages queued meanwhile hold the ones after it).
    pub turn: Option<i64>,
    /// The turn's session; an idle agent's, the bot's own session.
    pub session: String,
    pub backend: String,
    /// The login profile the agent runs on (`login_profiles::Running`), held again by the host that takes it over.
    #[serde(default)]
    pub profile: Option<String>,
    pub command: String,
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
    #[serde(default)]
    pub turn_notes: Vec<String>,
    /// The opening of what the agent streamed this turn (`Actor::agent_text`): a limit notice there makes the turn's
    /// refusal a usage limit, also once this turn is taken over.
    #[serde(default)]
    pub agent_text: String,
    pub seg: Option<OpenSeg>,
    pub message: Option<String>,
    /// Codync's MCP servers the session knows by another name (`codync_agent::mcp_names`).
    pub renamed: Option<codync_agent::mcp_names::Renamed>,
    /// What the agent reported running in the background (a command, a monitor), which it still runs.
    #[serde(default)]
    pub background: Vec<crate::hub::BackgroundTask>,
    /// The session's modes as the agent listed them, whether the bot's mode was set on it, and its Fast mode option:
    /// the agent lists them only as a session opens, so the next host holds them as this one did. A record without
    /// them (an older host's) leaves the session's modes unread (`Conn::modes_unread`).
    #[serde(default)]
    pub modes: Option<codync_agent::modes::Modes>,
    #[serde(default)]
    pub mode_set: bool,
    /// The bot's mode `mode_set` was true of: a bot the next host starts in another mode (a change that didn't reach
    /// this actor, `chat::work::align_threads`) gets that one set on the session before its next turn.
    #[serde(default)]
    pub bot_mode: Option<String>,
    #[serde(default)]
    pub fast_option: Option<Value>,
    /// The cards the agent's own requests left waiting (permission requests, questions): the next host keeps them open,
    /// and the shim's requests, sent again, come back to them (`agent::bot::kept_cards`).
    #[serde(default)]
    pub cards: Vec<String>,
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
    /// This host took it over.
    Adopted { idle: bool },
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
        }
    }
}

/// Reports `keeping` for a turn on `backend`.
pub(crate) fn report(hub: &Hub, keeping: Keeping, backend: Option<&str>) {
    let idle = matches!(
        keeping,
        Keeping::Left { idle: true } | Keeping::Adopted { idle: true } | Keeping::Stopped { idle: true, .. }
    );
    let (outcome, error) = match keeping {
        Keeping::Left { .. } => ("left", None),
        Keeping::Adopted { .. } => ("adopted", None),
        Keeping::Failed(why) | Keeping::Stopped { why, .. } => ("failed", Some(why.name())),
        Keeping::Unavailable(Unavailable::NoCopy) => ("unavailable", Some("no_copy")),
        Keeping::Unavailable(Unavailable::NoStart) => ("unavailable", Some("no_start")),
    };
    let mut props = Map::from_iter([("outcome".to_owned(), outcome.into()), ("idle".to_owned(), idle.into())]);
    if let Some(backend) = backend {
        props.insert("backend".to_owned(), backend.into());
    }
    if let Some(error) = error {
        props.insert("error".to_owned(), error.into());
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
    store.kv_set(&record(bot), &serde_json::to_string(kept)?)
}

/// The turns the last host left running, until each bot's actor takes its own.
#[derive(Default, Clone)]
pub struct Adoptions(Arc<Mutex<HashMap<String, Kept>>>);

impl Adoptions {
    /// Reads the records the last host left before any actor starts, and has every agent none of them names stopped
    /// before any new one starts ([`cleared`]): a turn resumed the old way never meets an agent still on it.
    pub fn restore(&self, hub: &Arc<Hub>) {
        let store = &hub.store;
        let mut kept = HashMap::new();
        for key in store.kv_prefix(RECORD) {
            let read = store.kv_get(&key).and_then(|v| serde_json::from_str::<Kept>(&v).ok());
            match (key.strip_prefix(RECORD), read) {
                (Some(bot), Some(record)) if enabled() => {
                    kept.insert(bot.to_owned(), record);
                }
                (_, read) => {
                    let backend = read.as_ref().map(|k| k.backend.as_str());
                    let why = if read.is_some() { Unkept::NotResumed } else { Unkept::Unreadable };
                    report(hub, Keeping::Failed(why), backend);
                    forget(store, &key);
                }
            }
        }
        let named: HashSet<PathBuf> = kept.values().map(|k| k.socket.clone()).collect();
        let sockets = codync_agent::shim::sockets(&dir());
        let orphans: Vec<PathBuf> = sockets.into_iter().filter(|socket| !named.contains(socket)).collect();
        clear(hub.clone(), orphans);
        *self.0.locked() = kept;
        let (unclaimed, hub) = (self.clone(), hub.clone());
        tokio::spawn(async move {
            tokio::time::sleep(UNCLAIMED).await;
            let left: Vec<(String, Kept)> = unclaimed.0.locked().drain().collect();
            for (bot, kept) in left {
                forget(&hub.store, &record(&bot));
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
        self.0.locked().values().flat_map(|kept| kept.cards.iter().cloned()).collect()
    }

    /// `bot`'s kept turn, once.
    pub(crate) fn take(&self, store: &Store, bot: &str) -> Option<Kept> {
        let kept = self.0.locked().remove(bot)?;
        forget(store, &record(bot));
        Some(kept)
    }
}

/// Whether the last host left `bot`'s turn running, for this one to take over; until its actor does.
pub(crate) fn left_running(store: &Store, bot: &str) -> bool {
    store.kv_get(&record(bot)).is_some()
}

fn record(bot: &str) -> String {
    format!("{RECORD}{bot}")
}

fn forget(store: &Store, key: &str) {
    if let Err(error) = store.kv_delete(key) {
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
    use serde_json::json;

    fn kept(profile: Option<&str>) -> Kept {
        Kept {
            socket: PathBuf::from("/tmp/shim.sock"),
            ack: 3,
            prompt: Some(7),
            turn: Some(2),
            session: "s".into(),
            backend: "claude".into(),
            profile: profile.map(str::to_owned),
            command: "claude-agent-acp".into(),
            init: json!({}),
            tools: HashMap::new(),
            plan_entry: None,
            sent: Vec::new(),
            last_text: None,
            turn_notes: Vec::new(),
            agent_text: String::new(),
            seg: None,
            message: None,
            renamed: None,
            background: Vec::new(),
            modes: None,
            mode_set: false,
            bot_mode: None,
            fast_option: None,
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
    fn a_record_from_before_profiles_reads_as_none() {
        let mut saved = serde_json::to_value(kept(Some("work"))).unwrap();
        saved.as_object_mut().unwrap().remove("profile");
        let read: Kept = serde_json::from_value(saved).unwrap();
        assert_eq!(read.profile, None);
    }

    #[test]
    fn a_turn_record_from_before_idle_agents_still_reads() {
        let mut saved = serde_json::to_value(kept(None)).unwrap();
        saved.as_object_mut().unwrap().remove("background");
        let read: Kept = serde_json::from_value(saved).unwrap();
        assert_eq!((read.prompt, read.turn), (Some(7), Some(2)));
        assert_eq!(read.background, Vec::new());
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
