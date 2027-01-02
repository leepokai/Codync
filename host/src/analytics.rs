//! Product analytics (`PostHog`), on unless the computer's owner turned it off
//! (`setAnalytics`). Events name the feature that was used and never carry content:
//! no message text, prompts, file names, paths or bot names.
//! What is collected and why: docs/features/analytics.md.

use crate::LockExt as _;
use crate::chat::own_action::{Approved, OwnAction};
use crate::hub::Hub;
use crate::store::Store;
use anyhow::Result;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tokio::sync::{mpsc, oneshot};

mod citations;
mod dream;
mod dream_failure;
pub mod errors;
mod event;
mod lifecycle;
mod link_failure;
mod mode_switch;
mod observe;
mod refused;
mod remote_work;
pub mod reported;
mod sandbox;
mod session;
mod side;
mod silence;
mod skills;
mod turbo;
mod turns;

pub use citations::{Citations, CitedVia, message_citations};
pub use dream::{dream_failed, dream_ran, memory_edited, memory_imported, memory_tool, refusal as memory_refusal};
pub use dream_failure::why_failed as dream_why_failed;
pub use event::Event;
#[cfg(any(target_os = "linux", test))]
pub use lifecycle::computer_use_turned_off;
#[cfg(unix)]
pub use lifecycle::screen_peer_refused;
pub use lifecycle::{
    AlertSkip, BrokenTurn, DiscoveryStage, KV_STARTED, KeeperState, PairedAccount, PathStage, SleepOutcome, Via,
    alert_pushed, alert_skipped, bot_actor_died, cloud_keeper_checked, cloud_sleep_asked, computer_capability,
    computer_refused, device_paired, discovery_failed, handshake_failed, host_started, host_update_finished,
    join_from_phone_answered, login_path_checked, login_typed, phone_connected, push_trimmed, remote_screen_finished,
};
pub use link_failure::LinkFailure;
pub use mode_switch::{MidTurn, ModeApplied, mode_applied_now, mode_switched_in_turn};
pub use observe::{answered, failed, observe_call};
pub use refused::{Refused, category};
pub use remote_work::{
    GrantRefused, GroupMember, GroupPost, GroupRead, GroupTurned, group_remote_member, group_remote_post,
    group_remote_read, group_remote_turn, group_remote_turn_served, remote_call, remote_call_served, remote_copy_held,
    remote_folder_used, remote_folders_dropped, remote_grant_changed, remote_grant_refused, remote_path_mixed,
    remote_sandbox_changed,
};
pub use reported::track;
pub use sandbox::{
    app_thread_held_to_ask, sandbox_failed, sandbox_held_changed, sandbox_lock_restored, sandbox_network_answered,
    sandbox_network_blocked, sandbox_setting_changed, sandbox_started,
};
pub use side::{SideCard, SideEnd, SideUnavailable, side_answered, side_asked, side_card, side_unavailable};
pub use silence::{SilenceEnd, turn_went_silent};
pub use skills::agent_skill_unlisted;
pub use turbo::{TurboLaunch, TurboRefusal, TurboWork, turbo_launch};
pub use turns::{
    Carried, CompactionFailure, HeldUpBy, IdleBy, IdleHold, IdleStop, IdleTimer, Knows, Missed, NetworkWait,
    ProjectWithheld, Rebase, RebaseCause, RebaseHeld, RebaseOutcome, RebaseVia, Recall, Resend, Retired, Returned,
    SessionKind, SessionStart, StalledStart, Steer, StepKind, StepsClosed, TurboTurn, TurnEnd, TurnOutcome, TurnSource,
    WorkBeside, agent_build_installed, agent_command_sent, agent_fell_back, agent_idle_held, agent_registry_missing,
    agent_retired, agent_returned, agent_server_started, agent_skills_remarked, agent_skills_unread,
    agent_switched_by_user, agent_tools_missing, approval_cut, approval_in_script, approval_unmatched, bot_held_up,
    cache_warming_applied, chat_model_picked, compact_size_raised, context_compacted, context_compaction_failed,
    context_rolled_over, decision_answer_waited, fallback_flapped, fallback_missed, fallback_reason_missing,
    fallback_unread, handoff_carried, job_fell_back, limit_reset_early, memory_notice, message_steered,
    model_fell_back, network_wait, opencode_logins_imported, parting_pass_cut, plugin_skills_checked,
    project_folder_withheld, queued_message_recalled, rebase, resend, saved_login_settled, session_start_stalled,
    session_started, skill_command_sent, stop_crossed_message, stop_forced, subagent_steps_closed,
    thread_fallbacks_stale, thread_phase_invalid, turn_finished, warm_patch, work_started_late,
};

const KV_ENABLED: &str = "analytics_enabled";
/// Set to `dev` on test machines (`CODYNC_ANALYTICS_ENV=dev`): their events say `env: dev`, outside every chart.
const KV_ENV: &str = "analytics_env";
/// The account the install id was merged into. An id merges into one account and a second is
/// refused, so a later account on this computer starts its own profile.
const KV_IDENTIFIED: &str = "analytics_identified";
/// Write-only project token: safe to ship in public builds.
const TOKEN: &str = "phc_rQHvxdSFKnMquPfMjmiMhXhM4tqJ5qCYsWuVEoFxCCWX";
const BATCH_URL: &str = "https://us.i.posthog.com/batch/";
const FLUSH_EVERY: Duration = Duration::from_secs(30);
/// Unsent events kept while offline; the oldest go first.
const MAX_PENDING: usize = 500;

/// Where a network of the user's computers failed (`network_failed`'s `stage`); a failed
/// `network*` call is `action` (`observe::failed`).
#[derive(Clone, Copy, Debug)]
pub enum NetworkStage {
    /// A saved network's node didn't start with the host.
    Start,
    /// A bot's letter to another computer didn't go (refused, or no such computer).
    Send,
    /// The outcome of another computer's request didn't go back.
    Reply,
    /// An expected final answer was queued while the pair was at its rate limit.
    ReplyDeferred,
    /// An older peer permanently refused a final answer at its pair limit.
    ReplyRateLimited,
    /// A letter from another computer couldn't be taken in.
    Receive,
    /// An answer came to a request whose letter Stop took back before it went to a computer that was away: it went
    /// after all.
    TakenBackAnswered,
    /// An answer didn't go at the level it carries (a Codync too old to read one, an agent there nothing can hold to it):
    /// whoever asked heard why instead.
    LevelUnread,
    /// A turn or a side question under a rule's ceiling (`auto`, `ask`) didn't start: the bot's agent has no mode careful
    /// enough.
    Ceiling,
    /// A network saved before the `auto` default couldn't keep the computers already in it at `allow`.
    Migrate,
    /// *Add to the network* for a cloud computer: the sealed invite didn't go, or the cloud computer couldn't open
    /// or use it (`remote::network_invites`).
    CloudInvite,
    /// The cloud didn't hear this computer's keys, by which the account's others know it for the user's own
    /// (`remote::own_computers`); the next pull sends them again.
    OwnKeys,
    /// Which members are cloud computers couldn't be kept for the next start (`network::cloud`).
    KeepClouds,
    /// What the other computers offer couldn't be kept for the next start (`network::offers`).
    KeepOffers,
}

/// A cloud computer joined a network with the sealed invite another computer of the account sent it.
pub fn network_joined_by_cloud(hub: &Hub) {
    capture(hub, Event::NetworkJoined, Map::from_iter([("via".into(), "cloud".into())]));
}

/// Reports a network step that failed; never the error's text, a name or an address.
pub fn network_failed(hub: &Hub, stage: NetworkStage) {
    let stage = match stage {
        NetworkStage::Start => "start",
        NetworkStage::Send => "send",
        NetworkStage::Reply => "reply",
        NetworkStage::ReplyDeferred => "reply_deferred",
        NetworkStage::ReplyRateLimited => "reply_rate_limited",
        NetworkStage::Receive => "receive",
        NetworkStage::TakenBackAnswered => "taken_back_answered",
        NetworkStage::LevelUnread => "level_unread",
        NetworkStage::Ceiling => "ceiling",
        NetworkStage::Migrate => "migrate",
        NetworkStage::CloudInvite => "cloud_invite",
        NetworkStage::OwnKeys => "own_keys",
        NetworkStage::KeepClouds => "keep_clouds",
        NetworkStage::KeepOffers => "keep_offers",
    };
    capture(hub, Event::NetworkFailed, Map::from_iter([("stage".into(), stage.into())]));
}

/// The user was shown none of the bots of `computers` of their own, which are away and of which nothing is known.
pub fn network_bots_unknown(hub: &Hub, computers: usize) {
    capture(hub, Event::NetworkBotsUnknown, Map::from_iter([("computers".into(), computers.into())]));
}

/// What became of a message the user queued behind a turn as the last host stopped (`queued_message_restored`).
#[derive(Clone, Copy, Debug)]
pub enum QueuedRestore {
    /// Handed to its bot's actor, in its place in the queue.
    Sent,
    /// Its chat is gone (a deleted bot, a group) or its actor doesn't run: marked failed.
    NoBot,
    /// A thread whose task ended since: nothing to answer it in, marked failed.
    TaskEnded,
}

/// Reports what became of a message queued as the last host stopped; never its text.
pub fn queued_message_restored(hub: &Hub, outcome: QueuedRestore) {
    let (outcome, reason) = match outcome {
        QueuedRestore::Sent => ("sent", None),
        QueuedRestore::NoBot => ("failed", Some("no_bot")),
        QueuedRestore::TaskEnded => ("failed", Some("task_ended")),
    };
    let mut p = Map::from_iter([("outcome".into(), outcome.into())]);
    if let Some(reason) = reason {
        p.insert("reason".into(), reason.into());
    }
    capture(hub, Event::QueuedMessageRestored, p);
}

/// A card the agent's own request raised (`card_kept`'s `kind`).
#[derive(Clone, Copy, Debug)]
pub enum CardKind {
    /// Its `session/request_permission`.
    Permission,
    /// Its question (an elicitation).
    Question,
}

/// What became of a card the last host left waiting on a kept agent's request (`card_kept`'s `outcome`).
#[derive(Clone, Copy, Debug)]
pub enum KeptCard {
    /// The request came again and waits on it.
    Bound,
    /// No request came back for it, or the agent wasn't taken over: it expired.
    Expired,
}

/// Reports a card the last host left waiting on a kept agent's request; never its text.
pub fn card_kept(hub: &Hub, kind: CardKind, outcome: KeptCard) {
    let kind = match kind {
        CardKind::Permission => "permission",
        CardKind::Question => "question",
    };
    let outcome = match outcome {
        KeptCard::Bound => "bound",
        KeptCard::Expired => "expired",
    };
    capture(hub, Event::CardKept, Map::from_iter([("kind".into(), kind.into()), ("outcome".into(), outcome.into())]));
}

/// Where a bot's mode didn't reach one of its sessions (`approvals_sync_failed`'s `stage`).
#[derive(Clone, Copy, Debug)]
pub enum ApprovalsStage {
    /// At host start a thread wasn't approved as its bot is (a change the last process didn't pass on); fixed then,
    /// before its actor starts. `freer`: the stale row's mode asked nothing while its bot's asks, the case that would
    /// matter were a thread ever to run from a stale row.
    Stale { freer: bool },
    /// A change of the bot's couldn't be saved to its threads.
    Save,
    /// A running turn's agent didn't switch to the new mode; it is switched again before its next turn.
    Switch,
    /// A bot's stored mode was an agent's that its new agent lacks, and it was rewritten to the stand-in it runs in, so
    /// every client shows the mode in effect.
    StandIn,
    /// A stand-in was applied, but no corresponding session mode could be shown.
    Display,
    /// The agent began a turn by itself on a side session its conversation holds, and its session didn't take the hold
    /// in time: the turn was stopped.
    OwnTurn,
}

/// `bot_model_dropped`: a session of a bot on `agent` opened on the agent's default model, as it no longer offers the
/// bot's (`agent::bot::model_refused`); `cleared` when the bot's stored model was cleared (a thread's comes from its bot
/// and isn't), `alias` when that model names a family (`fable`), not one version, `in_project` when the bot's project
/// sets it up in agent settings the chat doesn't use. Never which model: a custom one's name can be the user's own.
pub fn bot_model_dropped(hub: &Hub, agent: &str, cleared: bool, alias: bool, in_project: bool) {
    let p = Map::from_iter([
        ("agent".to_owned(), agent.into()),
        ("cleared".to_owned(), cleared.into()),
        ("alias".to_owned(), alias.into()),
        ("in_project".to_owned(), in_project.into()),
    ]);
    capture(hub, Event::BotModelDropped, p);
}

/// Reports that this host brought an older one's database up to date as it started: from which schema, how long it took
/// and how large the database is.
pub(crate) fn database_upgraded(hub: &Hub, from: i64, took: Duration) {
    let bytes = std::fs::metadata(crate::service::data_dir().join("codync.db")).map_or(0, |file| file.len());
    let p = Map::from_iter([
        ("from".to_owned(), from.into()),
        ("seconds".to_owned(), took.as_secs().into()),
        ("megabytes".to_owned(), (bytes / 1_000_000).into()),
    ]);
    capture(hub, Event::DatabaseUpgraded, p);
}

/// Reports handoff state that didn't read; never its key or value.
pub(crate) fn handoff_restore_failed(hub: &Hub, failed: &crate::store::Unreadable) {
    tracing::warn!(
        kind = failed.kind,
        version = failed.version,
        reason = failed.reason.name(),
        "handoff state didn't read"
    );
    let mut p =
        Map::from_iter([("kind".to_owned(), failed.kind.into()), ("reason".to_owned(), failed.reason.name().into())]);
    if let Some(version) = failed.version {
        p.insert("version".to_owned(), version.into());
    }
    capture(hub, Event::HandoffRestoreFailed, p);
}

/// Reports a bot's mode that didn't reach one of its sessions; never a name or the error's text.
pub fn approvals_sync_failed(hub: &Hub, stage: ApprovalsStage) {
    let mut p = Map::new();
    let stage = match stage {
        ApprovalsStage::Stale { freer } => {
            p.insert("freer".into(), freer.into());
            "stale"
        }
        ApprovalsStage::Save => "save",
        ApprovalsStage::Switch => "switch",
        ApprovalsStage::StandIn => "stand_in",
        ApprovalsStage::Display => "display",
        ApprovalsStage::OwnTurn => "own_turn",
    };
    p.insert("stage".into(), stage.into());
    capture(hub, Event::ApprovalsSyncFailed, p);
}

/// Reports how one of Codync's own actions was approved, with whether the bot's mode asks nothing (`free`): a card
/// with `free` and no ceiling would be the bug where Bypass permissions still asked for a dev server.
pub fn own_action_approval(hub: &Hub, action: OwnAction, how: Approved) {
    let free = how != Approved::Card;
    let action = match action {
        OwnAction::DevServer => "dev_server",
        OwnAction::Team => "team",
        OwnAction::Workflow => "workflow",
    };
    let how = match how {
        Approved::Mode => "mode",
        Approved::Card => "card",
        Approved::Ceiling => "ceiling",
    };
    let props = [("action".into(), action.into()), ("how".into(), how.into()), ("free".into(), free.into())];
    capture(hub, Event::OwnActionApproval, Map::from_iter(props));
}

/// Reports one of Codync's own actions moving on (`StoredAction`); never what it does.
pub fn stored_action(hub: &Hub, kind: &str, outcome: &str, restored: bool) {
    let props =
        [("kind".into(), kind.into()), ("outcome".into(), outcome.into()), ("restored".into(), restored.into())];
    capture(hub, Event::StoredAction, Map::from_iter(props));
}

/// What a coding agent's session did with its Network mailbox.
#[derive(Clone, Copy)]
pub enum SessionAction {
    /// It called for the first time and got an address.
    Registered,
    /// `set_name`.
    Renamed,
    /// A letter was left for it.
    Posted,
    /// `check_inbox` handed it letters.
    Read,
    /// It answered a request one of this computer's bots sent it.
    Answered,
    /// One of this computer's bots left it a request (also counted as `posted`).
    Asked,
    /// A bot's request couldn't be left: saving its notice or the letter failed.
    AskFailed,
    /// A bot's request to it waited a week unanswered and ended.
    Expired,
    /// Its full inbox dropped a bot's request unread.
    Dropped,
    /// Its agent ran our hook for the first time (it has the turn tier now).
    Hooked,
    /// A hook told it that letters wait.
    Told,
    /// Its MCP server waits to tell it of letters as they come (it has the push tier now).
    Pushes,
    /// Its MCP server told it that letters wait (waking it when idle).
    Pushed,
    /// A letter came but the session was woken too often this hour: it reads it itself.
    WakeLimited,
    /// Its MCP server couldn't write a notice to it (its inbox socket didn't take it).
    PushFailed,
    /// A read it was given was acknowledged (its MCP server wrote it, or the cloud passed the cursor back).
    Acked,
    /// Letters a read returned without an acknowledgment came back once more.
    Redelivered,
    /// A bot's reply to its request couldn't become a letter: its mailbox went meanwhile (`kind` `other`), or saving
    /// the letter failed.
    ReplyLost,
}

/// What happened to one of the account's cloud assistant apps (`remote::assistants`).
#[derive(Clone, Copy)]
pub enum AssistantAction {
    /// This computer first saw it in the account.
    Registered,
    /// A device renamed it here.
    Renamed,
    /// A device forgot it here.
    Forgotten,
}

/// The app's family, never its address or label; a rename or forget that failed (`error`) reports its category:
/// `taken` (the name was refused: taken, retired or without letters), `no_account`, `refused` (another cloud refusal) or `other` (the cloud
/// off or unreachable).
pub fn assistant_client(
    hub: &Hub,
    action: AssistantAction,
    family: crate::remote::assistants::AssistantFamily,
    error: Option<&anyhow::Error>,
) {
    use crate::remote::assistants::AssistantFamily;
    let action = match action {
        AssistantAction::Registered => "registered",
        AssistantAction::Renamed => "renamed",
        AssistantAction::Forgotten => "forgotten",
    };
    let family = match family {
        AssistantFamily::Chatgpt => "chatgpt",
        AssistantFamily::Claude => "claude",
        AssistantFamily::Grok => "grok",
        AssistantFamily::Other => "other",
    };
    let mut p = Map::from_iter([("action".into(), action.into()), ("client".into(), family.into())]);
    if let Some(error) = error {
        let category = match error.downcast_ref::<crate::remote::cloud::CloudError>().map(|e| e.code.as_str()) {
            Some("conflict") => "taken",
            Some("forbidden") => "no_account",
            Some(_) => "refused",
            None => "other",
        };
        p.insert("outcome".into(), "failed".into());
        p.insert("error".into(), category.into());
    }
    capture(hub, Event::AssistantClient, p);
}

/// Who called a Codync tool (`assistant_tool`).
#[derive(Clone, Copy)]
pub enum ToolCaller {
    Cloud,
    Session,
}

/// How a Codync tool call ended (`assistant_tool`'s `outcome`).
#[derive(Clone, Copy)]
pub enum ToolOutcome {
    Ok,
    Failed,
    /// Refused because the Codync cloud didn't name the assistant app: the cloud runs older code than this host
    /// (issue #741, a host release that reached computers before its cloud was deployed).
    OldCloud,
}

/// A cloud assistant's or session's tool call: the tool when it is one of Codync's (`unknown` else), who called,
/// and how it ended. Tracks `read_replies` against `check_inbox`, and the old name `message_bot`, for their removal.
pub fn assistant_tool(hub: &Hub, caller: ToolCaller, tool: &str, outcome: ToolOutcome) {
    let known = crate::chat::team::assistant::is_old_name(tool)
        || crate::chat::team::assistant::tools()
            .as_array()
            .is_some_and(|tools| tools.iter().any(|t| t["name"] == tool));
    let caller = match caller {
        ToolCaller::Cloud => "cloud",
        ToolCaller::Session => "session",
    };
    let p = Map::from_iter([
        ("tool".into(), (if known { tool } else { "unknown" }).into()),
        ("caller".into(), caller.into()),
        (
            "outcome".into(),
            match outcome {
                ToolOutcome::Ok => "ok",
                ToolOutcome::Failed => "failed",
                ToolOutcome::OldCloud => "old_cloud",
            }
            .into(),
        ),
    ]);
    capture(hub, Event::AssistantTool, p);
}

pub fn network_session(hub: &Hub, action: SessionAction, kind: codync_network::AgentKind) {
    capture(hub, Event::NetworkSession, session_properties(action, kind));
}

/// `network_session` `registered`: a session's first call. `named`: whether its MCP client named itself, where its MCP
/// server says; one that didn't is `other` whatever agent it is, and is never woken (#1395).
pub fn network_session_registered(hub: &Hub, kind: codync_network::AgentKind, named: Option<bool>) {
    let mut p = session_properties(SessionAction::Registered, kind);
    if let Some(named) = named {
        p.insert("named".into(), named.into());
    }
    capture(hub, Event::NetworkSession, p);
}

fn session_properties(action: SessionAction, kind: codync_network::AgentKind) -> Map<String, Value> {
    let action = match action {
        SessionAction::Registered => "registered",
        SessionAction::Renamed => "renamed",
        SessionAction::Posted => "posted",
        SessionAction::Read => "read",
        SessionAction::Answered => "answered",
        SessionAction::Asked => "asked",
        SessionAction::AskFailed => "ask_failed",
        SessionAction::Expired => "expired",
        SessionAction::Dropped => "dropped",
        SessionAction::Hooked => "hooked",
        SessionAction::Told => "told",
        SessionAction::Pushes => "pushes",
        SessionAction::Pushed => "pushed",
        SessionAction::WakeLimited => "wake_limited",
        SessionAction::PushFailed => "push_failed",
        SessionAction::Acked => "acked",
        SessionAction::Redelivered => "redelivered",
        SessionAction::ReplyLost => "reply_lost",
    };
    Map::from_iter([("action".into(), action.into()), ("kind".into(), kind.as_str().into())])
}

pub struct Analytics {
    enabled: Mutex<bool>,
    /// Every event's `env`: the build's, or `dev` on a test machine.
    env: &'static str,
    tx: mpsc::UnboundedSender<Msg>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<Msg>>>,
    session: Mutex<session::Session>,
    /// The UTC day each phone last connected (`phone_connected`), in memory only.
    phones: Mutex<HashMap<String, chrono::NaiveDate>>,
}

enum Msg {
    Event(Value),
    /// A panic, captured off the panicking thread (`errors::report_panics`).
    Report(errors::Report),
    /// Send what's queued now and answer when done.
    Flush(oneshot::Sender<()>),
}

impl Analytics {
    pub fn load(store: &Store) -> Self {
        // Test machines (Dev and end-to-end cloud computers) mark their events instead of guessing them from
        // location or version. Stored, so a release the machine updates to keeps the mark.
        if std::env::var("CODYNC_ANALYTICS_ENV").as_deref() == Ok("dev")
            && let Err(e) = store.kv_set(KV_ENV, "dev")
        {
            tracing::warn!(error = format!("{e:#}"), "couldn't mark this machine's analytics as dev");
        }
        let built = if option_env!("CODYNC_ENV") == Some("main") { "main" } else { "dev" };
        let env = if store.kv_get(KV_ENV).as_deref() == Some("dev") { "dev" } else { built };
        let enabled = store.kv_get(KV_ENABLED).as_deref() != Some("0");
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            enabled: Mutex::new(enabled),
            env,
            tx,
            rx: Mutex::new(Some(rx)),
            session: Mutex::default(),
            phones: Mutex::default(),
        }
    }

    pub fn state(&self) -> bool {
        *self.enabled.locked()
    }

    pub fn set_enabled(&self, store: &Store, on: bool) -> Result<()> {
        save_choice(store, on)?;
        *self.enabled.locked() = on;
        Ok(())
    }

    /// Drains queued analytics events in tests without spawning the flush worker.
    #[cfg(test)]
    pub(crate) fn take_events(&self) -> Vec<Value> {
        let mut rx = self.rx.locked().take().expect("analytics queue unread");
        let mut events = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Msg::Event(event) = msg {
                events.push(event);
            }
        }
        events
    }

    /// Drains queued exception reports in tests ([`errors::unexpected`]), without spawning the flush worker.
    #[cfg(test)]
    pub(crate) fn take_reports(&self) -> Vec<errors::Report> {
        let mut rx = self.rx.locked().take().expect("analytics queue unread");
        let mut reports = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Msg::Report(report) = msg {
                reports.push(report);
            }
        }
        reports
    }
}

/// Saves the owner's choice; a host that isn't running reads it when it starts (`Analytics::load`).
pub fn save_choice(store: &Store, on: bool) -> Result<()> {
    store.kv_set(KV_ENABLED, if on { "1" } else { "0" })
}

/// A phone's platform as the catalog names it.
fn platform(p: &str) -> &'static str {
    match p {
        "ios" => "ios",
        "android" => "android",
        "macos" => "macos",
        _ => "other",
    }
}

/// The platform of the paired phone `key` (`other` for one this computer doesn't have).
fn platform_of(hub: &Hub, key: &str) -> &'static str {
    platform(hub.store.device(key).as_ref().map_or("", |d| d.platform.as_str()))
}

/// Queues one event unless the owner turned analytics off. Signed in to a Codync account,
/// events are linked to that account; otherwise to this install's random id. Both get a
/// person profile.
pub fn capture(hub: &Hub, event: Event, properties: Map<String, Value>) {
    if let Some(pending) = prepare(hub, event, properties) {
        pending.send();
    }
}

/// An event built now (its timestamp and identity) but sent only once its outcome is known, from a task that has
/// no `Hub`: `send` it when the thing happened, drop it when it didn't.
pub struct Pending {
    tx: mpsc::UnboundedSender<Msg>,
    event: Value,
}

impl Pending {
    pub fn send(self) {
        let _ = self.tx.send(Msg::Event(self.event));
    }
}

#[cfg(test)]
impl Pending {
    /// A pending event and a check that reports whether it was sent.
    pub fn probe() -> (Self, impl FnMut() -> bool) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        (Self { tx, event: Value::Null }, move || rx.try_recv().is_ok())
    }
}

/// `capture`, held back: `None` when the owner turned analytics off.
pub fn prepare(hub: &Hub, event: Event, mut properties: Map<String, Value>) -> Option<Pending> {
    if !hub.analytics.state() {
        return None;
    }
    let account = hub.cloud.status().owner.map(|o| o.user_id);
    if let Some(user) = &account
        && hub.store.kv_get(KV_IDENTIFIED).is_none()
    {
        // Merges this install's earlier, anonymous events into the account.
        let identify = json!({"$anon_distinct_id": hub.host_id, "$process_person_profile": true});
        queue(hub, "$identify", user, identify.as_object().cloned().unwrap_or_default());
        if let Err(e) = hub.store.kv_set(KV_IDENTIFIED, user) {
            tracing::warn!(error = format!("{e:#}"), "couldn't save the analytics identity");
        }
    }
    properties.insert("$process_person_profile".into(), true.into());
    let event = event_json(hub, event.name(), account.as_deref().unwrap_or(&hub.host_id), properties);
    Some(Pending { tx: hub.analytics.tx.clone(), event })
}

fn queue(hub: &Hub, event: &str, distinct_id: &str, properties: Map<String, Value>) {
    let _ = hub.analytics.tx.send(Msg::Event(event_json(hub, event, distinct_id, properties)));
}

fn event_json(hub: &Hub, event: &str, distinct_id: &str, mut properties: Map<String, Value>) -> Value {
    properties.extend([
        ("$lib".into(), "codync-host".into()),
        ("app_version".into(), env!("CARGO_PKG_VERSION").into()),
        ("env".into(), hub.analytics.env.into()),
        ("$os".into(), std::env::consts::OS.into()),
        ("arch".into(), std::env::consts::ARCH.into()),
        // Joins this computer's events across accounts and with its phones' `computer_paired`.
        ("computer".into(), computer_tag(&hub.identity.computer_id()).into()),
        ("$session_id".into(), hub.analytics.session.locked().id(SystemTime::now()).to_string().into()),
    ]);
    json!({
        "event": event,
        "distinct_id": distinct_id,
        // When it happened, not when its batch left; the uuid makes a resent batch count once.
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "uuid": uuid::Uuid::new_v4().to_string(),
        "properties": properties,
    })
}

/// A computer's analytics key: a hash of its id, so a phone's `computer_paired` joins the
/// computer's events without revealing the id the relay knows it by.
pub fn computer_tag(computer_id: &str) -> String {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;
    let hash = Sha256::digest(format!("codync-analytics:{computer_id}"));
    hash[..8].iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Sends queued events in batches every `FLUSH_EVERY`; turning analytics off drops them.
pub fn start(hub: &Arc<Hub>) {
    // A unit test reads what its host queued itself (`Analytics::take_events`).
    if cfg!(test) {
        return;
    }
    let Some(mut rx) = hub.analytics.rx.locked().take() else { return };
    errors::report_panics(hub);
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut pending: Vec<Value> = Vec::new();
        let mut tick = tokio::time::interval(FLUSH_EVERY);
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Msg::Event(e)) => pending.push(e),
                    Some(Msg::Report(r)) => errors::capture_report(&hub, r),
                    Some(Msg::Flush(done)) => {
                        flush(&hub, &mut pending).await;
                        let _ = done.send(());
                    }
                    None => return,
                },
                _ = tick.tick() => flush(&hub, &mut pending).await,
            }
            if pending.len() > MAX_PENDING {
                pending.drain(..pending.len() - MAX_PENDING);
            }
        }
    });
}

async fn flush(hub: &Hub, pending: &mut Vec<Value>) {
    let on = hub.analytics.state();
    let sent = on && !pending.is_empty() && send(pending).await;
    if sent || !on {
        pending.clear();
    }
}

/// Sends what's queued now: before the host exits, so a restart or update loses nothing, and before a cloud computer's
/// machine stops (`remote::managed`).
pub async fn flush_now(hub: &Hub) {
    let (tx, rx) = oneshot::channel();
    if hub.analytics.tx.send(Msg::Flush(tx)).is_ok() {
        let _ = tokio::time::timeout(Duration::from_secs(3), rx).await;
    }
}

async fn send(batch: &[Value]) -> bool {
    // Debug builds (`cargo test`, `cargo run`) are throwaway hosts: each e2e test's fresh
    // home would count as a new user, and one built with `CODYNC_ENV=main` lands in production.
    if cfg!(debug_assertions) {
        return true;
    }
    let body = json!({"api_key": TOKEN, "batch": batch});
    match crate::http().post(BATCH_URL).json(&body).timeout(Duration::from_secs(15)).send().await {
        Ok(r) if r.status().is_success() => true,
        Ok(r) => {
            tracing::debug!(status = %r.status(), "analytics batch refused");
            // Refused for good (bad payload): retrying would only repeat it.
            r.status().is_client_error()
        }
        Err(e) => {
            tracing::debug!(error = format!("{e:#}"), "analytics batch not sent");
            false
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The events `report` queued on a throwaway host.
    pub(crate) fn queued(report: impl FnOnce(&Hub)) -> Vec<Value> {
        let dir = std::env::temp_dir().join(format!("codync-analytics-event-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "h".into(), identity, "t".into(), 0);
        report(&hub);
        let sent = drained(&hub);
        std::fs::remove_dir_all(&dir).unwrap();
        sent
    }

    /// The events `hub` queued so far; once per hub (the queue is taken).
    pub(crate) fn drained(hub: &Hub) -> Vec<Value> {
        use crate::LockExt as _;
        let mut rx = hub.analytics.rx.locked().take().unwrap();
        let mut sent = Vec::new();
        while let Ok(Msg::Event(event)) = rx.try_recv() {
            sent.push(event);
        }
        sent
    }

    #[test]
    fn on_until_the_owner_turns_it_off() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        assert!(Analytics::load(&store).state());
        Analytics::load(&store).set_enabled(&store, false).unwrap();
        assert!(!Analytics::load(&store).state(), "an off stays off");
        save_choice(&store, true).unwrap();
        assert!(Analytics::load(&store).state(), "a choice saved before the host starts counts");
    }

    #[test]
    fn a_test_machine_stays_marked_dev() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let built = if option_env!("CODYNC_ENV") == Some("main") { "main" } else { "dev" };
        assert_eq!(Analytics::load(&store).env, built);
        store.kv_set(KV_ENV, "dev").unwrap();
        assert_eq!(Analytics::load(&store).env, "dev", "the stored mark wins over the build's environment");
    }

    #[test]
    fn computer_tag_matches_the_iphone() {
        // Same vector as the iPhone's AnalyticsTests.
        assert_eq!(computer_tag("AAECAwQFBgcICQoLDA0ODw"), "2d6878bee20aba04");
    }

    #[test]
    fn the_install_id_merges_into_the_first_account_only() {
        use crate::remote::cloud::{Owner, update_status};
        let dir = std::env::temp_dir().join(format!("codync-analytics-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "h".into(), identity, "t".into(), 0);

        for user in ["user_1", "user_2"] {
            update_status(&hub, |s| s.owner = Some(Owner { user_id: user.into(), email: None }));
            capture(&hub, Event::AppOpened, Map::new());
        }

        let mut rx = hub.analytics.rx.locked().take().unwrap();
        let mut sent = Vec::new();
        while let Ok(Msg::Event(event)) = rx.try_recv() {
            sent.push(event);
        }
        assert_eq!(
            sent.iter().map(|e| (e["event"].as_str().unwrap(), e["distinct_id"].as_str().unwrap())).collect::<Vec<_>>(),
            [("$identify", "user_1"), ("app_opened", "user_1"), ("app_opened", "user_2")]
        );
        assert_eq!(sent[0]["properties"]["$anon_distinct_id"], "h");
        assert_eq!(hub.store.kv_get(KV_IDENTIFIED).as_deref(), Some("user_1"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
