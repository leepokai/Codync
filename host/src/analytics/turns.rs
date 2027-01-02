//! `turn_finished`: how each agent turn ended, never its text or the error's.

use super::{Event, capture};
use crate::agent::bot::{SegKind, Told};
use crate::hub::Hub;
use crate::store::BotConfig;
use codync_agent::acp::UnmatchedApproval;
use codync_agent::pi::ToolsMissing;
use codync_agent::registry::{FirstDownload, Installed, Launch};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;

/// How an agent's turn ended (`turn_finished`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnOutcome {
    /// `end_turn`: the agent finished.
    Done,
    /// The user stopped it.
    Stopped,
    /// The agent process or connection failed.
    Failed,
    /// It ended short of `end_turn` (output or step limit, refusal).
    Incomplete,
}

/// What started the turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnSource {
    User,
    Routine,
    Group,
    Bot,
    /// The host's own turn, with no message of the user's: the lead opening a call, the reports of the bot's tasks.
    Host,
    /// A follow-up the bot set for itself came due.
    FollowUp,
    /// The watchdog's look at one of the bot's tasks that seems stuck.
    Watchdog,
    /// One the agent began by itself in the bot's chat.
    Agent,
}

impl TurnSource {
    /// Its analytics word (`source`).
    pub const fn word(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Routine => "routine",
            Self::Group => "group",
            Self::Bot => "bot",
            Self::Host => "host",
            Self::FollowUp => "follow_up",
            Self::Watchdog => "watchdog",
            Self::Agent => "agent",
        }
    }
}

/// Whether a turn requested or ran under Antigravity's Turbo launch flag (`turn_finished`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurboTurn {
    Off,
    /// The actual agent process for this turn carried `--dangerously-skip-permissions`.
    Active,
    /// The bot requested Turbo, but the turn started without the flag (ceiling downgrade) or failed to start.
    Requested,
}

/// A turn that ended, as its actor knows it (`turn_finished`).
#[derive(Clone, Copy)]
pub struct TurnEnd<'a> {
    pub outcome: TurnOutcome,
    pub stop_reason: &'a str,
    pub failure: Option<&'a anyhow::Error>,
    pub source: TurnSource,
    /// Where the task a thread works came from (`chat::work::Source::kind`), as the turn began: the task may have
    /// ended since (a Stop, a run past its limit). Told only of a thread's turn.
    pub work: &'static str,
    pub ms: i64,
    /// What the host added to the prompt around the message, in bytes (its profile, notices, reminders).
    pub context_bytes: usize,
    /// How many paragraphs its instructions predate the prompt told (`chat::context::Missing`): told again
    /// after a turn that went through is the bug fixed in 2.57.1, where they came with every message.
    pub reminders: usize,
    /// How many warm patches the prompt carried (`warm_patch`).
    pub patches: usize,
    /// A refusal that stayed one though its opening text names a usage or rate limit
    /// (`codync_agent::acp::refusal::mentions_limit`): a limit notice the host doesn't recognize yet.
    pub refusal_mentions_limit: bool,
    /// An Antigravity `end_turn` whose final `"\n⚠ …\n"` chunk mentions a quota or limit yet wasn't recognized as one
    /// (`codync_agent::acp::refusal::antigravity_unrecognized_limit_chunk`): a new upstream wording to add.
    pub end_turn_mentions_limit: bool,
    /// The adapter's name (`agentInfo.name`): Codync's own for Claude Code and Codex (`codync-claude`,
    /// `codync-codex`), so their failures read apart from any other adapter's.
    pub adapter: Option<&'a str>,
    pub turbo: TurboTurn,
    /// The bot's own chat: its session's cache TTL after the turn (`codync_mem::cache_ttl`), whose source says how it is
    /// known.
    pub cache: Option<codync_mem::cache_ttl::CacheTtl>,
    /// The first turn after a rebase, on the cache that rebase ran on.
    pub rebased: Option<codync_mem::compaction::Cache>,
}

/// `turn_finished`: the bot's agent, how the turn ended, why it failed, how long it ran, the ceiling a network
/// rule held it to and, for a thread's turn, where its task came from; never its text or the error's.
pub fn turn_finished(hub: &Hub, bot: &BotConfig, turn: TurnEnd<'_>) {
    let TurnEnd {
        outcome,
        stop_reason,
        failure,
        source,
        work,
        ms,
        context_bytes,
        reminders,
        patches,
        refusal_mentions_limit,
        end_turn_mentions_limit,
        adapter,
        turbo,
        cache,
        rebased,
    } = turn;
    let failure = failure.map(failure_kind);
    let outcome = outcome_name(outcome, failure.map(|(kind, _)| kind));
    // ACP's stop reasons plus ours; anything else an adapter invents is just `other`.
    let stop_reason = match stop_reason {
        "end_turn" | "cancelled" | "max_tokens" | "max_turn_requests" | "refusal" | "error" | "start_failed" => {
            stop_reason
        }
        _ => "other",
    };
    let mut p = json!({"agent": bot.backend, "outcome": outcome, "stop_reason": stop_reason, "source": source.word(), "seconds": ms.max(0) / 1000, "context_bytes": context_bytes, "reminders": reminders, "patches": patches});
    if let Some(ttl) = cache {
        p["cache_ttl_source"] = ttl.source.as_str().into();
        p["cache_warm_minutes"] = (ttl.warm_for / 60_000).into();
        p["cache_cold_minutes"] = ttl.cold_after.map(|c| c / 60_000).into();
    }
    if let Some(rebased) = rebased {
        p["rebased"] = rebased.as_str().into();
    }
    let held = hub.ceilings.held(&bot.id);
    let access = held.access();
    if access.is_ceiling() {
        p["ceiling"] = access.word().into();
        if held.is_from_message() {
            p["ceilingFrom"] = "message".into();
        }
    }
    // A thread's turn: where the task it works came from, so the work a bot gave away is told from its chat.
    if bot.in_box() {
        p["work"] = work.into();
    }
    if refusal_mentions_limit {
        p["refusal_mentions_limit"] = true.into();
    }
    if end_turn_mentions_limit {
        p["end_turn_mentions_limit"] = true.into();
    }
    if let Some(adapter) = adapter {
        p["adapter"] = adapter.into();
    }
    match turbo {
        TurboTurn::Off => {}
        TurboTurn::Active => {
            p["turbo"] = true.into();
            p["turbo_requested"] = true.into();
        }
        TurboTurn::Requested => {
            p["turbo"] = false.into();
            p["turbo_requested"] = true.into();
        }
    }
    if let Some((kind, rpc)) = failure {
        p["error"] = kind.into();
        if let Some(rpc) = rpc {
            p["rpc_code"] = rpc.code.into();
            p["agent_reason"] = agent_reason(rpc).into();
        }
    }
    capture(hub, Event::TurnFinished, p.as_object().cloned().unwrap_or_default());
}

/// An agent that sends keep-warm pings of its own started: `agent`, `state` (`on`, `off`, `unknown`) and `from` (`bot`:
/// the bot's *Keep the cache warm*, `agent`: the user's own agent config or the agent's own).
pub fn cache_warming_applied(hub: &Hub, p: &Value) {
    capture(hub, Event::CacheWarmingApplied, p.as_object().cloned().unwrap_or_default());
}

/// A turn that failed only because the agent isn't installed or signed in on this computer is
/// `needs_setup`, not `failed`: the user has a step to take, nothing broke.
fn outcome_name(outcome: TurnOutcome, error: Option<&str>) -> &'static str {
    match outcome {
        TurnOutcome::Done => "done",
        TurnOutcome::Stopped => "stopped",
        TurnOutcome::Failed if matches!(error, Some("sign_in" | "not_installed")) => "needs_setup",
        TurnOutcome::Failed => "failed",
        TurnOutcome::Incomplete => "incomplete",
    }
}

/// `approval_cut`: a request was too big for its approval card to hold, so the card says how much it leaves out. Never
/// which tool, nor how big.
pub fn approval_cut(hub: &Hub, agent: &str) {
    capture(hub, Event::ApprovalCut, obj(json!({"agent": agent})));
}

/// `approval_unmatched`: an approval card stands alone, away from the tool call it is about, and why. Never which tool.
pub fn approval_unmatched(hub: &Hub, agent: &str, why: UnmatchedApproval) {
    capture(hub, Event::ApprovalUnmatched, obj(json!({"agent": agent, "reason": why.as_str()})));
}

/// `approval_in_script`: a call a script made asked for approval, and how much of it the agent said. Never what it was.
pub fn approval_in_script(hub: &Hub, agent: &str, told: Told) {
    capture(hub, Event::ApprovalInScript, obj(json!({"agent": agent, "told": told.as_str()})));
}

/// When the host ended the calls of a subagent that its agent never ends itself (Devin).
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepsClosed {
    /// As the agent said their subagent ended.
    WithSubagent,
    /// As they came, after that.
    Late,
    /// Only with the turn, their subagent's end never heard: their spinners ran until then, the bug (#867).
    WithTurn,
}

/// `subagent_steps_closed`: how many calls of a subagent the host ended because its agent left them open, and when.
/// Never what they are.
pub fn subagent_steps_closed(hub: &Hub, agent: &str, when: StepsClosed, steps: usize) {
    capture(hub, Event::SubagentStepsClosed, obj(json!({"agent": agent, "when": when, "steps": steps})));
}

/// What a bot waited for (`bot_held_up`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldUpBy {
    /// Which programs its agent runs, read from the system (`agent::bot::background_work`).
    Programs,
    /// A version of its own folder, saved before its turn (`agent::versions`).
    FolderVersion,
}

/// `bot_held_up`: a bot waited `seconds` for one step around its agent's work, taking no message meanwhile.
pub fn bot_held_up(hub: &Hub, by: HeldUpBy, seconds: u64) {
    capture(hub, Event::BotHeldUp, obj(json!({"by": by, "seconds": seconds})));
}

/// `stop_forced`: the agent of a turn the user stopped ignored the cancel until the host stopped its process.
/// `adapter`: as `turn_finished`'s, so Codync's own adapters read apart. What the turn was doing then: `tool`, the kind
/// of a tool call still running (`execute`, `other`, ...); `streaming`, `text` or `thought` when it was writing one;
/// `silent_secs`, how long the agent had sent nothing (long: it hung before the Stop).
pub fn stop_forced(
    hub: &Hub,
    agent: &str,
    adapter: Option<&str>,
    tool: Option<&str>,
    streaming: Option<SegKind>,
    silent_secs: u64,
) {
    let streaming = streaming.map(SegKind::name);
    capture(
        hub,
        Event::StopForced,
        obj(
            json!({"agent": agent, "adapter": adapter, "tool": tool, "streaming": streaming, "silent_secs": silent_secs}),
        ),
    );
}

/// How a turn's start that waited on its agent went on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StalledStart {
    /// The agent did what was asked of it, after the user allowed it.
    Allowed,
    /// The user turned it down.
    TurnedDown,
    /// The agent gave it up by itself.
    Failed,
    /// It never answered.
    Timeout,
    /// The user (or what else ends a turn) stopped the start.
    Stopped,
}

/// `session_start_stalled`: before `agent` heard a turn's prompt, it kept `request` (an ACP session method, without
/// `session/`) waiting: `asked`, a card asked the user something first, or it didn't answer.
pub fn session_start_stalled(hub: &Hub, agent: &str, request: &str, outcome: StalledStart, seconds: u64, asked: bool) {
    capture(
        hub,
        Event::SessionStartStalled,
        obj(json!({"agent": agent, "request": request, "outcome": outcome, "seconds": seconds, "asked": asked})),
    );
}

/// `agent_fell_back`: a turn moved on from `agent` to the bot's next one, and why (never the error's text).
/// `login_profile`: the step it left or the one taking over runs on a login profile (never which). `step`: whether
/// the next step is another model on the same login or another login. `done_bytes`: the size of what the agent taking
/// over hears the failed attempt did (`carry::so_far`, 0 when nothing), so a summary that grows unbounded again shows.
pub fn agent_fell_back(
    hub: &Hub,
    agent: &str,
    login_profile: bool,
    reason: crate::agent::fallback::Reason,
    step: StepKind,
    done_bytes: usize,
) {
    let p = json!({"agent": agent, "reason": reason, "step": step, "done_bytes": done_bytes});
    let p = on_login_profile(p, login_profile);
    capture(hub, Event::AgentFellBack, p.as_object().cloned().unwrap_or_default());
}

/// Why [`fallback_missed`] couldn't move a turn on.
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Missed {
    NoAttempt,
    OwnTurnNoReason,
    NotResent,
    Unread,
    /// An agent the turn failed on could answer again (it signed in, its limit reset), and the turn ended all the same.
    CameBack,
}

/// `fallback_missed`: a bot with fallbacks had a turn fail on `agent` that the chain couldn't take on.
pub fn fallback_missed(hub: &Hub, agent: &str, cause: Missed) {
    capture(hub, Event::FallbackMissed, obj(json!({"agent": agent, "cause": cause})));
}

/// `fallback_missed` for an `error` that nothing the host reads explains (`acp::failure_words`), so the bot stayed.
/// `agent_reason`: what a looser look at its words finds, which says what the list there lacks.
pub fn fallback_unread(hub: &Hub, agent: &str, error: &codync_agent::acp::RpcError) {
    let p = json!({"agent": agent, "cause": Missed::Unread, "agent_reason": reason_of(&error.message)});
    capture(hub, Event::FallbackMissed, obj(p));
}

/// `fallback_reason_missing`: the chat's line of a move down the chain couldn't say why the bot left `agent`.
pub fn fallback_reason_missing(hub: &Hub, agent: &str) {
    capture(hub, Event::FallbackReasonMissing, obj(json!({"agent": agent})));
}

/// `thread_fallbacks_stale`: at host start a thread headed by `agent` still fell back along a chain its bot has since
/// changed.
pub fn thread_fallbacks_stale(hub: &Hub, agent: &str) {
    capture(hub, Event::ThreadFallbacksStale, obj(json!({"agent": agent})));
}

/// `chat_model_picked`: the user picked `agent` in a bot chat's message box, while on a fallback or not; `on_command`:
/// another agent, which runs on the command of the chain's step on it.
pub fn chat_model_picked(hub: &Hub, agent: &str, on_fallback: bool, on_command: bool) {
    capture(
        hub,
        Event::ChatModelPicked,
        obj(json!({"agent": agent, "onFallback": on_fallback, "onCommand": on_command})),
    );
}

/// What the step a turn fell back to changes (`agent_fell_back`'s `step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    /// Another model on the same login, in the same session.
    Model,
    /// Another login: another agent, or another login profile of it.
    Login,
}

/// How a conversation went back to the agent heading its chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Returned {
    /// At a turn's start, its rest over.
    Auto,
    /// Switch back, or a pick of it. `had_room`, a failure: a usage limit still held it though its usage had room
    /// (`fallback::rests_with_room`), so the user had to.
    Manual { had_room: bool },
}

/// `agent_returned`: a conversation left a fallback for `agent`, the head of its chain.
pub fn agent_returned(hub: &Hub, agent: &str, trigger: Returned) {
    let p = match trigger {
        Returned::Auto => json!({"agent": agent, "trigger": "auto"}),
        Returned::Manual { had_room } => json!({"agent": agent, "trigger": "manual", "hadRoom": had_room}),
    };
    capture(hub, Event::AgentReturned, obj(p));
}

/// `limit_reset_early`: a check of `agent`'s usage showed that the limit its login rested for was reset before its time,
/// so the rest ended; `resent` turns that waited for it went out.
pub fn limit_reset_early(hub: &Hub, agent: &str, resent: usize) {
    capture(hub, Event::LimitResetEarly, obj(json!({"agent": agent, "resent": resent})));
}

/// `fallback_flapped`: `agent` failed again soon after a conversation went back to it; its rest doubled.
pub fn fallback_flapped(hub: &Hub, agent: &str, reason: crate::agent::fallback::Reason) {
    capture(hub, Event::FallbackFlapped, obj(json!({"agent": agent, "reason": reason})));
}

/// `job_fell_back`: a one-shot job (`fallback::jobs`), `work` (`name`, `title`, `dream` or `side`), moved past `agent`,
/// the first of its bot's list; `to` answered it, or none did.
pub fn job_fell_back(hub: &Hub, work: &str, agent: &str, to: Option<&str>) {
    let outcome = if to.is_some() { "answered" } else { "failed" };
    capture(hub, Event::JobFellBack, obj(json!({"work": work, "agent": agent, "to": to, "outcome": outcome})));
}

/// `model_fell_back`: model `from`'s failure moved a conversation to model `to` on the same login of `agent`: Claude
/// Code's model family, or the model's id (`fallback::rest::model_key`).
pub fn model_fell_back(hub: &Hub, agent: &str, from: &str, to: &str) {
    capture(hub, Event::ModelFellBack, obj(json!({"agent": agent, "from": from, "to": to})));
}

/// `resend`: a turn every agent of the chain rested for, as it waits for the first to recover: `scheduled` (it
/// waits; `pastSignIn` when it stopped on a fallback that needs a sign-in and waits for an agent above it instead),
/// `sent` (`signIn` when a sign-in sent it before its time, with `stillResting`, a failure, when every agent of its
/// chain rests all the same; `earlyReset` when a limit reset before its time did) or `cancelled`.
pub fn resend(hub: &Hub, state: Resend) {
    let p = match state {
        Resend::Scheduled { past_sign_in: true } => json!({"outcome": "scheduled", "pastSignIn": true}),
        Resend::Scheduled { past_sign_in: false } => json!({"outcome": "scheduled"}),
        Resend::Sent => json!({"outcome": "sent"}),
        Resend::SentOnSignIn { still_resting } => {
            json!({"outcome": "sent", "signIn": true, "stillResting": still_resting})
        }
        Resend::SentOnEarlyReset => json!({"outcome": "sent", "earlyReset": true}),
        Resend::Cancelled => json!({"outcome": "cancelled"}),
        Resend::ResumedToo => json!({"outcome": "resumed_too"}),
    };
    capture(hub, Event::Resend, obj(p));
}

/// How a turn waiting for an agent's limit to reset stands (`resend`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resend {
    /// It waits; `past_sign_in`: it stopped on a fallback that needs a sign-in, and waits for an agent above it.
    Scheduled {
        past_sign_in: bool,
    },
    /// Its time came.
    Sent,
    /// A sign-in it needed sent it before its time. `still_resting`, a failure: every agent of its chain rests all the
    /// same, so it only fails again.
    SentOnSignIn {
        still_resting: bool,
    },
    /// The provider reset the limit it waited for before its time.
    SentOnEarlyReset,
    Cancelled,
    /// A failure: the host starts with a turn it both resumes and sends again, so the agent gets it twice.
    ResumedToo,
}

/// How a turn the network went down under stands (`network_wait`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkWait<'a> {
    /// The offline turn couldn't be saved for retry.
    SaveFailed,
    /// It failed offline on `agent`, which would otherwise have moved on for `reason`.
    Waiting {
        agent: &'a str,
        reason: crate::agent::fallback::Reason,
    },
    /// The network came back and it went out again; `rests_ended` rests the outage caused ended with it.
    Resent {
        rests_ended: usize,
    },
    Cancelled,
}

/// `network_wait`: a turn waiting for the network.
pub fn network_wait(hub: &Hub, state: NetworkWait) {
    let p = match state {
        NetworkWait::Waiting { agent, reason } => json!({"outcome": "waiting", "agent": agent, "reason": reason}),
        NetworkWait::Resent { rests_ended } => json!({"outcome": "resent", "restsEnded": rests_ended}),
        NetworkWait::SaveFailed => json!({"outcome":"save_failed"}),
        NetworkWait::Cancelled => json!({"outcome": "cancelled"}),
    };
    capture(hub, Event::NetworkWait, obj(p));
}

pub(super) fn obj(v: Value) -> serde_json::Map<String, Value> {
    match v {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    }
}

/// `agent_switched_by_user`: the user moved a bot's chat or a thread (also in `thread_model_switched`) with a
/// conversation to `agent` (`login_profile`: on a login profile, never which), and its next message carries a recap.
pub fn agent_switched_by_user(hub: &Hub, agent: &str, login_profile: bool) {
    let p = on_login_profile(json!({"agent": agent}), login_profile);
    capture(hub, Event::AgentSwitchedByUser, p.as_object().cloned().unwrap_or_default());
}

/// `memory_notice`: what a session's next message said of a memory change (`chat::memory::Notice`).
pub fn memory_notice(hub: &Hub, outcome: crate::chat::memory::Notice) {
    capture(hub, Event::MemoryNotice, serde_json::Map::from_iter([("outcome".into(), json!(outcome))]));
}

/// `warm_patch`: a warm patch of `kind` went out to agent `agent` with a turn's message.
pub fn warm_patch(hub: &Hub, agent: &str, kind: crate::prompt::PatchKind) {
    let props = serde_json::Map::from_iter([("agent".into(), json!(agent)), ("kind".into(), json!(kind.as_ref()))]);
    capture(hub, Event::WarmPatch, props);
}

/// `p` with `loginProfile: true` when a login profile is involved, as the sign-in events mark it (`observe`).
fn on_login_profile(mut p: Value, login_profile: bool) -> Value {
    if login_profile {
        p["loginProfile"] = true.into();
    }
    p
}

/// What an agent taking over the main chat was told first (`handoff_carried`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Carried {
    /// A new session: the conversation so far.
    Recap,
    /// A new session after the user moved the bot to another folder: the conversation so far, told as its own.
    Move,
    /// A new session after the user switched the bot's model: the conversation so far, told as its own.
    Model,
    /// A new session in the mode the user picked, which the one before couldn't take: the conversation so far, told as
    /// its own.
    Mode,
    /// A session it had before: what happened since it left.
    CatchUp,
    /// A new session after the user rewound the chat: the conversation up to that point, told as its own.
    Rewind,
    /// A new session Codync rebased the chat into, its agent having no compact command: the conversation so far.
    Rebase,
    /// A new session of a thread or group chat that couldn't begin as a fork: its home's chat so far.
    Chat,
}

/// `handoff_carried`: `agent` took over a bot's chat and was told `bytes` of it first (never the text).
/// `login_profile`: it runs on a login profile (never which). `window_known`: a recap or catch-up sized to the agent's window.
pub fn handoff_carried(hub: &Hub, agent: &str, login_profile: bool, kind: Carried, bytes: usize, window_known: bool) {
    let p = json!({"agent": agent, "kind": kind, "bytes": bytes, "window_known": window_known});
    let p = on_login_profile(p, login_profile);
    capture(hub, Event::HandoffCarried, p.as_object().cloned().unwrap_or_default());
}

/// Why a bot's agent stopped between turns (`agent_retired`); the next message starts it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Retired {
    /// Every session sat unused for its [`IdleStop`].
    Idle,
    /// A thread's turn (a routine's run among them) ended with no other session open.
    RoutineFinished,
    /// A thread's turn ended and the agent couldn't close its session, which holds MCP servers (Cursor can't close one).
    SessionNotClosed,
    /// A round of a conversation was over, and its side's session with it (`chat::rounds`).
    RoundOver,
    /// The agent dropped Codync's MCP servers from a live session (OpenCode 2.x after an idle while, #508), so it
    /// started again and reopened the session with them.
    ServersLost,
    /// Kept running since an earlier turn, the agent refused a new session with an internal error of no category (its
    /// files gone from under it): it starts again once, where before 2.65.0 every message failed until it stopped.
    SessionRefused,
    /// It refused a message as busy though no turn of it ran (Kimi Code after an early Stop), and would have refused
    /// every one after it: it starts again once and the message goes out to it.
    PromptRefused,
    /// A sandboxed plan thread's turn ended where its settings can only be put back afterwards (Landlock): the next turn
    /// starts a new process, whose sandbox takes them as they are then.
    SandboxTurnEnded,
    /// The user changed the keys it was started with: its next turn starts a new process with them, where before 2.67.1
    /// it went on with the old ones until it stopped. Sent as they change.
    KeysChanged,
    /// It had said nothing for long, and the user had it started again.
    WentSilent,
}

/// What set how long an unused agent waits before it stops (`agent_retired`'s `timer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleTimer {
    /// Its reopened session reads the provider's still-warm cache, so a short wait costs only a relaunch.
    ResumeWarm,
    /// Just past how long the provider keeps the bot's prompts cached.
    CacheLife,
    /// 30 minutes: a thread's agent, or one whose cache life isn't known.
    Fixed,
}

/// How long an unused agent waits before it stops, counted from its last turn's end, and what set that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleStop {
    pub timer: IdleTimer,
    pub after: Duration,
}

/// `agent_retired`: a bot's `agent` stopped to give back its processes, and why; an idle stop also says how long it
/// waited, what set that, and how many of the servers the agent left running ended with it, which is a bug.
pub fn agent_retired(hub: &Hub, agent: &str, reason: Retired, idle: Option<(IdleStop, usize)>) {
    let mut p = json!({"agent": agent, "reason": reason});
    if let Some((stop, servers)) = idle {
        p["servers"] = json!(servers);
        p["timer"] = json!(stop.timer);
        p["idle_minutes"] = json!(stop.after.as_secs() / 60);
    }
    capture(hub, Event::AgentRetired, p.as_object().cloned().unwrap_or_default());
}

/// What kept an idle agent running (`agent_idle_held`'s `what`), told by the held processes' program names, which
/// never leave the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleHold {
    /// git among them (Claude Code's file watcher in a form the host doesn't recognize, or a git command left running).
    Git,
    /// An interpreter (node, python, bun…): a dev server or a script.
    Runtime,
    /// Only shells.
    Shell,
    /// Any other program.
    Other,
    /// What it reports running inside its own process (a workflow, a subagent). In a bot's own chat its idle stop ended
    /// those before 2.65.0.
    Reported,
    /// The processes couldn't be listed, or ended before they were looked at.
    Unsure,
}

/// `agent_idle_held`: a bot's idle `agent` kept running, with its sessions, for what it runs detached or reports.
pub fn agent_idle_held(hub: &Hub, agent: &str, what: IdleHold) {
    capture(hub, Event::AgentIdleHeld, obj(json!({"agent": agent, "what": what})));
}

/// Why a bot's session started without one of its projects (`project_folder_withheld`'s `reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectWithheld {
    /// The agent takes no folders besides its own (`additionalDirectories`): one that holds to its workspace refuses
    /// the project's files, the bug of #803.
    Unsupported,
    /// A project isn't a folder on this computer (moved or deleted).
    Missing,
    /// The agent takes the agent settings of every folder it is given, and the user hasn't turned the project's on.
    SettingsOff,
}

/// `project_folder_withheld`: a bot's `agent` session started without one of the bot's projects, and why.
pub fn project_folder_withheld(hub: &Hub, agent: &str, reason: ProjectWithheld) {
    capture(hub, Event::ProjectFolderWithheld, obj(json!({"agent": agent, "reason": reason})));
}

/// `parting_pass_cut`: a bot's reply on `agent` ended in a pass after saying something, which was cut from it.
pub fn parting_pass_cut(hub: &Hub, agent: &str) {
    capture(hub, Event::PartingPassCut, obj(json!({"agent": agent})));
}

/// How a session that may begin as a fork of another began: a fork, or new and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStart {
    Fork,
    /// The agent can't fork.
    Unsupported,
    /// The session it would copy doesn't exist yet.
    NoSource,
    /// The agent refused the fork.
    Failed,
    /// On another agent or login than its home's session is on now, or a thread on another model.
    OtherAgent,
}

/// What a session that opened as [`SessionStart`] knows of its home's chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Knows {
    /// All of it: a fork.
    Copy,
    /// What its home's next agent would be told (`agent::bot::fallback::home`).
    Handover,
    /// Nothing: its home had nothing to tell.
    Nothing,
}

/// Which session [`SessionStart`] is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// A two-bot conversation's side session.
    Conversation,
    /// The bot's chat in a group the user made.
    Room,
    /// A thread (a task's, the user's, a routine run's).
    Thread,
}

/// `session_started`.
pub fn session_started(hub: &Hub, agent: &str, kind: SessionKind, start: SessionStart, knows: Knows) {
    let p = json!({"agent": agent, "kind": kind, "start": start, "knows": knows});
    capture(hub, Event::SessionStarted, p.as_object().cloned().unwrap_or_default());
}

/// `opencode_logins_imported`: the registry OpenCode standing in for an installed 1.x was told to import `auth.json`'s
/// new logins again ([`Reimport`](codync_agent::opencode::Reimport)), or couldn't look
/// ([`ReimportFailure`](codync_agent::opencode::ReimportFailure)).
pub fn opencode_logins_imported(hub: &Hub, outcome: impl Serialize) {
    let p = json!({"outcome": outcome});
    capture(hub, Event::OpencodeLoginsImported, p.as_object().cloned().unwrap_or_default());
}

/// `saved_login_settled`: what became of the login set aside while `agent` signed in.
pub fn saved_login_settled(hub: &Hub, agent: &str, outcome: codync_agent::backends::Settled) {
    let p = json!({"agent": agent, "outcome": outcome});
    capture(hub, Event::SavedLoginSettled, p.as_object().cloned().unwrap_or_default());
}

/// `agent_server_started`: which server an agent with a choice of two started on (`none`: nothing started), and why
/// not its own CLI ([`LaunchTrail`](codync_agent::backends::LaunchTrail)); nothing for every other agent or launch.
pub fn agent_server_started(hub: &Hub, agent: &str, report: Option<codync_agent::backends::LaunchReport>) {
    let Some(report) = report else { return };
    let server = report.server.map_or("none", codync_agent::backends::Server::as_str);
    let mut p = json!({"agent": agent, "server": server});
    if let Some(fallback) = report.fallback {
        p["fallback"] = fallback.as_str().into();
    }
    if agent == "antigravity"
        && report.server == Some(codync_agent::backends::Server::Registry)
        && let Some(build) = codync_agent::backends::antigravity::registry_build()
    {
        p["registry_build"] = build.as_str().into();
    }
    if agent == "antigravity" && codync_agent::backends::antigravity::take_moved() {
        p["cli_moved"] = true.into();
    }
    capture(hub, Event::AgentServerStarted, p.as_object().cloned().unwrap_or_default());
}

/// `thread_phase_invalid`: a working task's thread was found in no phase (`found_by`: `idle`, `sweep`, `watchdog`).
pub fn thread_phase_invalid(hub: &Hub, agent: &str, found_by: &str) {
    let p = json!({"agent": agent, "found_by": found_by});
    capture(hub, Event::ThreadPhaseInvalid, p.as_object().cloned().unwrap_or_default());
}

/// `work_started_late`: `count` waiting tasks of a bot could start, and only the hourly look found them.
pub fn work_started_late(hub: &Hub, count: usize) {
    let p = json!({"count": count});
    capture(hub, Event::WorkStartedLate, p.as_object().cloned().unwrap_or_default());
}

/// `context_compacted`: a bot's agent summarized its chat by itself (mid-turn, at its context limit, or `idle`: with no
/// turn running, which Codync keeps off in every agent that has a setting for it), under which of the user's
/// thresholds. Codync's own compactions are `rebase`s.
pub fn context_compacted(hub: &Hub, agent: &str, threshold: codync_mem::compaction::Threshold, idle: bool) {
    let p = json!({"agent": agent, "threshold": threshold.kind(), "idle": idle});
    capture(hub, Event::ContextCompacted, p.as_object().cloned().unwrap_or_default());
}

/// What started a rebase, or made its condition hold (`rebase`'s `cause`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RebaseCause {
    /// The user's own compaction (`/compact` typed or picked).
    Manual,
    /// *Summarize long chats* at a turn's end.
    Threshold,
    IdleTick,
    TurnEnd,
    BackgroundEnd,
    ThreadEnd,
    /// A warm patch was added (a change to the bot's settings or tools).
    Patch,
    /// The computer or the host woke up.
    Wake,
    /// A message came, which waits for the rebase.
    Message,
    /// Another turn of the chat is about to begin (a follow-up, another bot's reply), which waits for it too.
    NextTurn,
}

/// How a rebase folded the conversation in (`rebase`'s `via`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebaseVia {
    /// The agent's own compact command, then a restart into the same session.
    Compact,
    /// A new session seeded with Codync's recap, where the agent has no compact command.
    Fresh,
    /// The agent's own compact command alone, beside the work the agent runs.
    InPlace(WorkBeside),
}

impl RebaseVia {
    fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Fresh => "fresh",
            Self::InPlace(_) => "in_place",
        }
    }
}

/// The work an agent ran as its chat was compacted beside it (`rebase`'s `jobs`), and how much of it was lost by the
/// time that was over (`jobs_lost`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkBeside {
    pub jobs: usize,
    pub lost: usize,
}

/// What kept a due rebase from running (`rebase`'s `held`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RebaseHeld {
    /// A turn, or a card waiting on the user.
    Turn,
    Queue,
    /// The agent compacts the chat by itself.
    Compacting,
    /// Work the agent runs detached.
    Background,
    /// One of the bot's threads works.
    Threads,
    /// An agent taken over from the last host waits to be replaced.
    Adopted,
    /// Past the size, but too little was added since its last compaction (`codync_mem::compaction::Due::LittleNew`).
    LittleNew,
}

/// How a rebase came out (`rebase`'s `outcome`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebaseOutcome {
    Done,
    Failed,
    Skipped(RebaseHeld),
}

/// Whether the time and the size of an idle chat's compaction were the user's own (`rebase`'s `time`, `idle_minutes`
/// and `size`), so what is recommended shows against what people pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleBy {
    pub own_time: bool,
    /// How long the chat was to sit idle.
    pub minutes: i64,
    pub own_size: bool,
}

/// One rebase, as `rebase` reports it: never the patches' text.
pub struct Rebase<'a> {
    pub agent: &'a str,
    /// Which chat of its bot it ran in ([`BotConfig::chat_kind`]).
    pub chat: &'static str,
    pub cache: codync_mem::compaction::Cache,
    /// The context it folds, in tokens; 0 when the agent never told it.
    pub context: u64,
    pub cause: RebaseCause,
    pub via: RebaseVia,
    /// The warm patch kinds it folds in.
    pub patches: &'a [crate::prompt::PatchKind],
    /// The context was past the size alone rebases it for.
    pub size: bool,
    /// Set for one whose size and idle time made it due.
    pub idle: Option<IdleBy>,
    pub outcome: RebaseOutcome,
}

/// `rebase`: Codync rebased a bot's chat, or found it due and held.
pub fn rebase(hub: &Hub, r: &Rebase<'_>) {
    let mut reasons: Vec<&str> = r.patches.iter().map(AsRef::as_ref).collect();
    if r.size {
        reasons.push("size");
    }
    let outcome = match r.outcome {
        RebaseOutcome::Done => "done",
        RebaseOutcome::Failed => "failed",
        RebaseOutcome::Skipped(_) => "skipped",
    };
    let mut p = json!({"agent": r.agent, "chat": r.chat, "cache": r.cache.as_str(), "context_tokens": r.context,
        "cause": r.cause, "via": r.via.as_str(), "reasons": reasons, "outcome": outcome});
    if let RebaseVia::InPlace(WorkBeside { jobs, lost }) = r.via {
        p["jobs"] = jobs.into();
        p["jobs_lost"] = lost.into();
    }
    if let RebaseOutcome::Skipped(held) = r.outcome {
        p["held"] = json!(held);
    }
    if let Some(IdleBy { own_time, minutes, own_size }) = r.idle {
        let whose = |own: bool| if own { "own" } else { "recommended" };
        p["time"] = whose(own_time).into();
        p["idle_minutes"] = minutes.into();
        p["size"] = whose(own_size).into();
    }
    capture(hub, Event::Rebase, p.as_object().cloned().unwrap_or_default());
}

/// `context_rolled_over`: a full chat is offered a new conversation instead of another compaction, and what ruled that
/// out. `little_gained` is also where a size from before a compaction, taken for what it left, would show.
pub fn context_rolled_over(
    hub: &Hub,
    agent: &str,
    threshold: codync_mem::compaction::Threshold,
    reason: codync_mem::compaction::LoopGuard,
) {
    let p = json!({"agent": agent, "threshold": threshold.kind(), "reason": reason});
    capture(hub, Event::ContextRolledOver, p.as_object().cloned().unwrap_or_default());
}

/// Why a compaction came to nothing or to less than it should (`context_compaction_failed`): one Codync ran with the
/// agent's command, or for `NoSummary` any compaction Claude Code reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionFailure {
    /// The command's turn ended in an error.
    TurnFailed,
    /// The command's turn was stopped (by the user, or the agent answered `cancelled`): nothing is rebased.
    Cancelled,
    /// The turn ended without an error, but the agent said the compaction failed (Claude Code answers a failed one as
    /// done): nothing is rebased.
    Failed,
    /// Kimi Code answers before it has compacted, and never said that it was done: nothing is rebased. Above zero, its
    /// words changed.
    Unfinished,
    /// The turn ended, but the agent neither reported a compaction nor its context use falling: counted as one anyway.
    Unconfirmed,
    /// Claude Code compacted, but its summary never came: the chat's line and the next handoff go without it.
    NoSummary,
    /// Claude Code gave up: its context filled up again right after each compaction, at a size of the user's own.
    SizeTooSmall,
    /// The same with no size set.
    Thrashing,
}

pub fn context_compaction_failed(hub: &Hub, agent: &str, reason: CompactionFailure) {
    let p = json!({"agent": agent, "reason": reason});
    capture(hub, Event::ContextCompactionFailed, p.as_object().cloned().unwrap_or_default());
}

/// `compact_size_raised`: Claude Code's summaries left too much for the user's size, so the conversation got a larger one.
pub fn compact_size_raised(hub: &Hub, agent: &str, chosen: u64, raised: u64) {
    let p = json!({"agent": agent, "chosen": chosen, "raised": raised});
    capture(hub, Event::CompactSizeRaised, p.as_object().cloned().unwrap_or_default());
}

/// What became of a queued message handled before its turn (`message_steered`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Steer {
    /// The agent took it into its running turn.
    Joined,
    /// The turn ended first: it is the next one.
    Next,
    /// The agent can't steer: the user's turn stopped for it.
    Interrupted,
    /// Other work runs (a routine, a room, another bot): it is next in line.
    MovedUp,
    /// The agent refused it or didn't answer: it waits for its turn.
    Failed,
    /// Its level is stricter than the running turn's ceiling: it waits for a turn of its own.
    Held,
}

/// `message_steered`: the agent and what became of the message. `answer`: it answers a choice card, which goes to the
/// running turn by itself.
pub fn message_steered(hub: &Hub, agent: &str, how: Steer, answer: bool) {
    let p = json!({"agent": agent, "how": how, "answer": answer});
    capture(hub, Event::MessageSteered, p.as_object().cloned().unwrap_or_default());
}

/// `decision_answer_waited`: the answer to a choice card has its turn (`chat`: in a bot's chat or a thread) after it
/// waited `seconds` behind another, and `why` that one didn't take it. Before 2.65.0 no running turn was handed one.
pub fn decision_answer_waited(
    hub: &Hub,
    agent: &str,
    chat: &str,
    why: crate::chat::decision::AnswerWait,
    seconds: i64,
) {
    let p = json!({"agent": agent, "chat": chat, "why": why, "seconds": seconds});
    capture(hub, Event::DecisionAnswerWaited, p.as_object().cloned().unwrap_or_default());
}

/// `stop_crossed_message`: a Stop came while a message the chat already showed was still on its way to the bot, and
/// cancelled it. Before 2.65.0 that message ran to its end.
pub fn stop_crossed_message(hub: &Hub, agent: &str) {
    let p = json!({"agent": agent});
    capture(hub, Event::StopCrossedMessage, p.as_object().cloned().unwrap_or_default());
}

/// What came of the user's Edit on a queued message (`queued_message_recalled`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Recall {
    /// It came back to the message box.
    Recalled,
    /// The agent has it or is taking it.
    TooLate,
    /// It isn't there any more, or the bot didn't answer.
    Failed,
}

/// `queued_message_recalled`: what came of it, how many files came back with it, whether it waited in a task's
/// thread and what the user pressed (`via`), and whether a draft was already in the box (`draftMerged`). Never the
/// text.
pub fn queued_message_recalled(
    hub: &Hub,
    outcome: Recall,
    files: usize,
    thread: bool,
    ask: crate::agent::bot::RecallAsk,
) {
    let p =
        json!({"outcome": outcome, "files": files, "thread": thread, "via": ask.via, "draftMerged": ask.draft_merged});
    capture(hub, Event::QueuedMessageRecalled, p.as_object().cloned().unwrap_or_default());
}

/// `skill_command_sent`: the user's message asked for skills by `/<id>`, at its start or later in the text (a
/// composer chip), and how many: Codync's (`skills`), the agent's own named later in the text (`agent_skills`), and
/// those of the agent's whose file was gone, so they went as plain text (`agent_skills_missing`).
/// Never which skills: a custom one's name can be the user's own.
pub fn skill_command_sent(hub: &Hub, asked: crate::market::SkillsAsked) {
    let p = json!({
        "place": asked.place,
        "skills": asked.skills,
        "agent_skills": asked.agent_skills,
        "agent_skills_missing": asked.agent_skills_missing,
    });
    capture(hub, Event::SkillCommandSent, p.as_object().cloned().unwrap_or_default());
}

/// `agent_command_sent`: the user sent one of the agent's own `/` commands, which went to it as typed. Only which
/// agent: a command's name can be the user's own.
pub fn agent_command_sent(hub: &Hub, agent: &str) {
    let p = json!({"agent": agent});
    capture(hub, Event::AgentCommandSent, p.as_object().cloned().unwrap_or_default());
}

/// Why a turn failed, as a category (plus the agent's JSON-RPC error, for its code and own
/// category): never the error's text, which can hold paths and agent output.
pub(super) fn failure_kind(e: &anyhow::Error) -> (&'static str, Option<&codync_agent::acp::RpcError>) {
    use crate::agent::fallback::{Reason, reason};
    use codync_agent::acp::{Failure, FailureKind, RpcError};
    // `downcast_ref` rather than the chain: it finds a `Failure` added as context too (`FailureKind::StartRace`).
    if let Some(f) = e.downcast_ref::<Failure>() {
        let kind = match f.kind {
            FailureKind::NotSetUp => "not_installed",
            // Its download from the ACP registry, or Node.js's, failed (#783).
            FailureKind::InstallFailed if e.chain().any(|cause| cause.downcast_ref::<reqwest::Error>().is_some()) => {
                "download"
            }
            // `agent_build_installed` says at which step.
            FailureKind::InstallFailed => "install_failed",
            FailureKind::Timeout => "timeout",
            FailureKind::Exited if codync_agent::registry::fast_agent_entry_missing(e) => "fast_agent_entry_missing",
            FailureKind::Exited => "exited",
            FailureKind::NoModel => "no_model",
            FailureKind::ModeMissing => "mode_missing",
            FailureKind::StartRace => "start_race",
            // Cursor refused an untrusted folder (`codync_agent::trust`): its card asks the user (fixed in 2.65.0).
            FailureKind::FolderUntrusted => "folder_untrusted",
        };
        return (kind, None);
    }
    if let Some(f) = e.downcast_ref::<crate::agent::bot::StartFailure>() {
        return (f.kind.category(), None);
    }
    // The user moved the turn on (`turn_went_silent`).
    if e.is::<crate::agent::bot::WentSilent>() {
        return ("went_silent", None);
    }
    // Codync's own doing, not the agent's (`bot_actor_died`).
    if e.is::<crate::agent::bot::Broke>() {
        return ("actor_died", None);
    }
    // A background job (dreaming, naming) or side question that got no answer, and a dreaming run's unreadable one.
    if let Some(ended) = e.downcast_ref::<crate::chat::oneshot::JobEnded>() {
        return (ended.category(), None);
    }
    if e.is::<crate::chat::memory::NoPlan>() {
        return ("no_plan", None);
    }
    // A routine run's or workflow step's session setup ran past its time limit.
    if e.is::<crate::chat::work::SetupTimedOut>() {
        return ("setup_timeout", None);
    }
    // The same two tests that put a sign-in card in the chat (`invite_sign_in`, `fall_back`).
    if codync_agent::acp::needs_sign_in(e) || reason::of(e) == Some(Reason::SignedOut) {
        return ("sign_in", None);
    }
    for cause in e.chain() {
        if let Some(r) = cause.downcast_ref::<RpcError>() {
            return ("agent_error", Some(r));
        }
        // Never `not_installed`: agents start through the shell, so a missing one exits instead,
        // and a NotFound here is the host's own (a bot's missing folder).
        if cause.downcast_ref::<std::io::Error>().is_some() {
            return ("io", None);
        }
        // An HTTP request of the host's own failed while starting the agent.
        if cause.downcast_ref::<reqwest::Error>().is_some() {
            return ("download", None);
        }
    }
    ("other", None)
}

/// What an agent's error answer is about: the adapter's own category, else [`reason_of`] its message.
pub(super) fn agent_reason(rpc: &codync_agent::acp::RpcError) -> &str {
    rpc.kind.as_deref().unwrap_or_else(|| reason_of(&rpc.message))
}

/// What an agent error without the adapter's own category is about, read from its message, which
/// itself never leaves the computer. Checked in order: the first match wins. A status code counts
/// only as a word of its own, not inside a token count or an id.
fn reason_of(message: &str) -> &'static str {
    const REASONS: &[(&str, &[&str])] = &[
        ("session_ended", &["session has ended", "session not found", "no session"]),
        ("rate_limit", &["rate limit", "rate_limit", "too many requests", "429"]),
        ("quota", &["quota", "usage limit", "credit balance", "billing", "insufficient", "402"]),
        ("overloaded", &["overloaded", "529", "503", "unavailable", "capacity"]),
        ("context", &["context length", "context window", "maximum context", "too long", "token limit"]),
        // Before `network`: an agent whose own connection went to the user's proxy ("connecting through a SOCKS
        // proxy requires python-socks").
        ("proxy", &["proxy"]),
        (
            "network",
            &[
                "econn",
                "enotfound",
                "etimedout",
                "fetch failed",
                "network",
                "socket",
                "getaddrinfo",
                "connection error",
                "timed out",
                "timeout",
            ],
        ),
        ("provider", &["provider", "api key", "api_key", "base url"]),
        // Last: many messages name a model in passing.
        ("model", &["model"]),
    ];
    let message = message.to_lowercase();
    let words: Vec<&str> = message.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let says = |w: &str| if w.bytes().all(|b| b.is_ascii_digit()) { words.contains(&w) } else { message.contains(w) };
    REASONS.iter().find(|(_, patterns)| patterns.iter().any(|w| says(w))).map_or("unknown", |(reason, _)| reason)
}

/// `agent_skills_remarked`: as the host started, saved agent command lists in `bots` chats had their skills marked
/// wrong and were marked again. `marked` counts commands saved unmarked (the bug: a leading agent skill wasn't a chip
/// until the bot's agent started again); `unmarked` those whose skill file went since, which is normal.
pub fn agent_skills_remarked(hub: &Hub, bots: usize, marked: usize, unmarked: usize) {
    capture(hub, Event::AgentSkillsRemarked, obj(json!({"bots": bots, "marked": marked, "unmarked": unmarked})));
}

/// `plugin_skills_checked`: as the host started, how many plugins' `<plugin>:<name>` commands in saved lists are
/// skills (chips), commands, or `unknown`: found neither where the plugin is installed, the failure.
pub fn plugin_skills_checked(hub: &Hub, skills: usize, commands: usize, unknown: usize) {
    capture(hub, Event::PluginSkillsChecked, obj(json!({"skills": skills, "commands": commands, "unknown": unknown})));
}

/// `agent_skills_unread`: the list of what the built-in `agent` brings misses `skills` skills in its own folder.
pub fn agent_skills_unread(hub: &Hub, agent: &str, skills: usize) {
    capture(hub, Event::AgentSkillsUnread, obj(json!({"agent": agent, "skills": skills})));
}

/// `agent_registry_missing`: the first download of the ACP registry failed on a host with no saved copy, or a later try
/// got it.
pub fn agent_registry_missing(hub: &Hub, first: FirstDownload) {
    let p = match first {
        FirstDownload::Failed(error) => json!({"outcome": "failed", "error": error}),
        FirstDownload::Recovered { attempts, waited } => {
            json!({"outcome": "recovered", "attempts": attempts, "seconds": waited.as_secs()})
        }
    };
    capture(hub, Event::AgentRegistryMissing, obj(p));
}

/// `agent_build_installed`: a registry build was installed (`outcome` `installed`, its `seconds`) or failed to (`failed`,
/// its `error` category). An npm build installed is what makes later starts skip npm (#762).
pub fn agent_build_installed(hub: &Hub, installed: &Installed) {
    let kind = match installed.kind {
        Launch::Download => "download",
        Launch::Npx => "npm",
        Launch::Uvx => "uv",
    };
    let p = match installed.outcome {
        Ok(took) => json!({"agent": installed.agent, "kind": kind, "outcome": "installed", "seconds": took.as_secs()}),
        Err(error) => json!({"agent": installed.agent, "kind": kind, "outcome": "failed", "error": error}),
    };
    capture(hub, Event::AgentBuildInstalled, obj(p));
}

/// `agent_tools_missing`: the chat was told its agent runs with none of Codync's tools, and why (#1313).
pub fn agent_tools_missing(hub: &Hub, agent: &str, why: ToolsMissing) {
    capture(hub, Event::AgentToolsMissing, obj(json!({"agent": agent, "reason": why})));
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_mem::cache_ttl::{CacheTtl, Source};

    /// #803's failure event names the agent and why, never the project's path.
    #[test]
    fn a_withheld_project_names_the_agent_and_why_not_the_folder() {
        let sent = crate::analytics::tests::queued(|hub| {
            project_folder_withheld(hub, "antigravity", ProjectWithheld::Unsupported);
            project_folder_withheld(hub, "claude", ProjectWithheld::Missing);
            project_folder_withheld(hub, "antigravity", ProjectWithheld::SettingsOff);
        });
        let props: Vec<_> = sent
            .iter()
            .filter(|e| e["event"] == "project_folder_withheld")
            .map(|e| (e["properties"]["agent"].clone(), e["properties"]["reason"].clone()))
            .collect();
        let expected = [("antigravity", "unsupported"), ("claude", "missing"), ("antigravity", "settings_off")];
        assert_eq!(props, expected.map(|(agent, reason)| (json!(agent), json!(reason))));
    }

    #[test]
    fn a_failed_turn_names_its_kind_not_its_text() {
        use anyhow::Context as _;
        use codync_agent::acp::{Failure, FailureKind, RpcError};
        let code = |e: &anyhow::Error| {
            let (kind, rpc) = failure_kind(e);
            (kind, rpc.map(|r| r.code))
        };
        let setup = Failure::error(FailureKind::NotSetUp, "Codex isn't set up on this computer.");
        assert_eq!(code(&setup), ("not_installed", None));
        let hung = Err::<(), _>(Failure::error(FailureKind::Timeout, "no answer")).context("starting");
        assert_eq!(code(&hung.expect_err("failed")), ("timeout", None));
        let exited = Failure::error(FailureKind::Exited, "agent process exited");
        assert_eq!(code(&exited), ("exited", None));
        let missing_entry = exited.context("ModuleNotFoundError: No module named 'fast_agent_acp'").context("starting");
        assert_eq!(code(&missing_entry), ("fast_agent_entry_missing", None));
        let raced = Err::<(), _>(Failure::error(FailureKind::Exited, "agent process exited"))
            .context(Failure::new(FailureKind::StartRace, "table settings already exists"))
            .context("starting");
        assert_eq!(code(&raced.expect_err("failed")), ("start_race", None));
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "/Users/me/bin/agent");
        let spawn = Err::<(), _>(missing).context("starting `/Users/me/bin/agent`");
        assert_eq!(code(&spawn.expect_err("failed")), ("io", None));
        let request = reqwest::Client::new().get("not a url").build().expect_err("not a url");
        let download = Err::<(), _>(request).context("downloading agent.zip for an-agent");
        let download = download.context(Failure::new(FailureKind::InstallFailed, "installing an-agent"));
        assert_eq!(code(&download.expect_err("failed")), ("download", None));
        let checksum = anyhow::anyhow!("download checksum mismatch for an-agent")
            .context(Failure::new(FailureKind::InstallFailed, "installing an-agent"));
        assert_eq!(code(&checksum.context("starting")), ("install_failed", None));
        let rpc_error = |code, message: &str, kind: Option<&str>| {
            anyhow::Error::new(RpcError { code, message: message.into(), kind: kind.map(Into::into) })
        };
        assert_eq!(code(&rpc_error(-32000, "Authentication required", None)), ("sign_in", None));
        assert_eq!(code(&rpc_error(-32603, "Internal error", Some("authentication_failed"))), ("sign_in", None));
        assert_eq!(code(&rpc_error(-32603, "OAuth token has expired", None)), ("sign_in", None));
        assert_eq!(code(&rpc_error(-32603, "Internal error: /Users/me", None)), ("agent_error", Some(-32603)));
        let limited = rpc_error(-32603, "x", Some("rate_limit"));
        assert_eq!(failure_kind(&limited).1.and_then(|r| r.kind.as_deref()), Some("rate_limit"));
        assert_eq!(code(&anyhow::anyhow!("something else")), ("other", None));
    }

    /// A turn that didn't start for a reason of the host's own names it, not `other` (`mode_missing` on the bot's own
    /// agent, `no_session`, `not_running`, `none_started`), and a refused model option isn't `no_model`.
    #[test]
    fn a_turn_that_didnt_start_names_why() {
        use crate::agent::bot::{StartFailure, StartKind};
        use crate::agent::fallback::reason;
        let kind = |e: &anyhow::Error| failure_kind(e).0;
        let mode = StartFailure::error(StartKind::ModeMissing, "Codex doesn't have plan");
        assert_eq!((kind(&mode), reason::of(&mode)), ("mode_missing", None), "the bot's own agent: no fallback");
        assert_eq!(kind(&StartFailure::no_session()), "no_session");
        assert_eq!(kind(&StartFailure::not_running()), "not_running");
        assert_eq!(kind(&StartFailure::error(StartKind::NoneStarted, "agent failed to start")), "none_started");
        let option = StartFailure::error(StartKind::OptionRefused, "Couldn't select model o3 with effort=max");
        assert_eq!(kind(&option), "option_refused");
        assert_eq!(serde_json::to_value(reason::of(&option)).unwrap(), "optionRefused");
    }

    #[test]
    fn a_fall_back_says_whether_it_changed_model_or_login() {
        use crate::LockExt as _;
        use crate::agent::fallback::Reason;
        use crate::chat::calls::context::tests::hub;
        let hub = hub();
        agent_fell_back(&hub, "claude", false, Reason::UsageLimit, StepKind::Model, 0);
        agent_fell_back(&hub, "codex", true, Reason::SignedOut, StepKind::Login, 120);
        let mut rx = hub.analytics.rx.locked().take().expect("nothing read it yet");
        let mut steps = Vec::new();
        let mut done = Vec::new();
        while let Ok(super::super::Msg::Event(event)) = rx.try_recv() {
            steps.push(event["properties"]["step"].clone());
            done.push(event["properties"]["done_bytes"].clone());
        }
        assert_eq!(steps, [json!("model"), json!("login")]);
        assert_eq!(done, [json!(0), json!(120)]);
    }

    #[test]
    fn a_rebase_says_why_it_ran_and_what_held_one() {
        use crate::LockExt as _;
        use crate::chat::calls::context::tests::hub;
        use codync_mem::compaction::Cache;
        let hub = hub();
        let patches = [crate::prompt::PatchKind::Connectors, crate::prompt::PatchKind::Settings];
        let ran = Rebase {
            agent: "claude",
            chat: "chat",
            cache: Cache::Warm,
            context: 180_000,
            cause: RebaseCause::Message,
            via: RebaseVia::Compact,
            patches: &patches,
            size: true,
            idle: Some(IdleBy { own_time: true, minutes: 120, own_size: false }),
            outcome: RebaseOutcome::Done,
        };
        rebase(&hub, &ran);
        let held = RebaseOutcome::Skipped(RebaseHeld::Threads);
        rebase(&hub, &Rebase { cache: Cache::Cold, idle: None, outcome: held, ..ran });
        let beside = RebaseVia::InPlace(WorkBeside { jobs: 3, lost: 1 });
        rebase(&hub, &Rebase { chat: "thread", via: beside, patches: &[], ..ran });
        let mut rx = hub.analytics.rx.locked().take().expect("nothing read it yet");
        let mut events = Vec::new();
        while let Ok(super::super::Msg::Event(event)) = rx.try_recv() {
            events.push(event["properties"].clone());
        }
        assert_eq!(events[0]["reasons"], json!(["connectors", "settings", "size"]));
        assert_eq!(
            (&events[0]["cause"], &events[0]["via"], &events[0]["outcome"]),
            (&json!("message"), &json!("compact"), &json!("done"))
        );
        assert_eq!(
            (&events[0]["time"], &events[0]["idle_minutes"], &events[0]["size"]),
            (&json!("own"), &json!(120), &json!("recommended"))
        );
        assert!(events[0].get("held").is_none() && events[1].get("time").is_none());
        assert_eq!(
            (&events[1]["cache"], &events[1]["outcome"], &events[1]["held"]),
            (&json!("cold"), &json!("skipped"), &json!("threads"))
        );
        assert_eq!((&events[0]["chat"], &events[0]["context_tokens"]), (&json!("chat"), &json!(180_000)));
        assert!(events[0].get("jobs").is_none(), "only one in place runs beside work");
        let in_place = &events[2];
        assert_eq!((&in_place["chat"], &in_place["via"]), (&json!("thread"), &json!("in_place")));
        assert_eq!((&in_place["jobs"], &in_place["jobs_lost"]), (&json!(3), &json!(1)));
    }

    #[test]
    fn a_threads_turn_says_where_its_task_came_from() {
        use crate::LockExt as _;
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let own = bot("b1", "Ada", "/nowhere");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..own.clone() };
        // Its box holds no task at work any more: a run the user stopped has ended by the time its turn does.
        let turn = TurnEnd {
            outcome: TurnOutcome::Stopped,
            stop_reason: "cancelled",
            failure: None,
            source: TurnSource::Routine,
            work: "routine",
            ms: 0,
            context_bytes: 0,
            reminders: 0,
            patches: 0,
            refusal_mentions_limit: false,
            end_turn_mentions_limit: false,
            adapter: Some("codync-claude"),
            turbo: TurboTurn::Off,
            cache: None,
            rebased: None,
        };
        let codex = CacheTtl::between(30 * 60_000, Some(CacheTtl::ONE_DAY), Source::Default);
        turn_finished(&hub, &own, TurnEnd { cache: Some(codex), ..turn });
        turn_finished(&hub, &thread, turn);
        let mut rx = hub.analytics.rx.locked().take().expect("nothing read it yet");
        let mut work = Vec::new();
        let mut cache = Vec::new();
        while let Ok(super::super::Msg::Event(event)) = rx.try_recv() {
            assert_eq!(event["properties"]["adapter"], "codync-claude");
            work.push(event["properties"]["work"].clone());
            let p = &event["properties"];
            cache.push((
                p["cache_ttl_source"].clone(),
                p["cache_warm_minutes"].clone(),
                p["cache_cold_minutes"].clone(),
            ));
        }
        assert_eq!(work, [Value::Null, json!("routine")], "the bot's own turn in its chat has none");
        assert_eq!(cache[0], (json!("default"), json!(30), json!(1440)), "its chat's TTL and how it is known");
        assert_eq!(cache[1].0, Value::Null, "a thread's turn has none");
    }

    #[test]
    fn a_turn_the_user_must_set_up_is_not_a_failure() {
        use codync_agent::acp::{AUTH_REQUIRED, Failure, FailureKind, RpcError};
        let failed = |e: anyhow::Error| outcome_name(TurnOutcome::Failed, Some(failure_kind(&e).0));
        assert_eq!(failed(Failure::error(FailureKind::NotSetUp, "Codex isn't set up")), "needs_setup");
        assert_eq!(failed(RpcError { code: AUTH_REQUIRED, message: "x".into(), kind: None }.into()), "needs_setup");
        assert_eq!(failed(RpcError { code: -32603, message: "x".into(), kind: None }.into()), "failed");
        assert_eq!(outcome_name(TurnOutcome::Done, None), "done");
    }

    #[test]
    fn an_uncategorized_agent_error_gets_a_reason_from_its_message() {
        assert_eq!(reason_of("The Claude Agent session has ended"), "session_ended");
        assert_eq!(reason_of("429 Too Many Requests: rate limit reached for model x"), "rate_limit");
        assert_eq!(reason_of("Your credit balance is too low"), "quota");
        assert_eq!(reason_of("Overloaded"), "overloaded");
        assert_eq!(reason_of("Internal error (connecting through a SOCKS proxy requires python-socks)"), "proxy");
        assert_eq!(reason_of("prompt is too long: 210000 tokens"), "context");
        assert_eq!(reason_of("prompt is too long: 205290 tokens > 200000 maximum"), "context", "529 inside a count");
        assert_eq!(reason_of("Error 503 Service Unavailable"), "overloaded");
        assert_eq!(reason_of("Model not found: openai/gpt-x"), "model");
        assert_eq!(reason_of("fetch failed (ECONNRESET)"), "network");
        assert_eq!(reason_of("API Error: Connection error."), "network");
        assert_eq!(reason_of("Request timed out"), "network");
        assert_eq!(reason_of("fetch failed while loading the model list"), "network");
        assert_eq!(reason_of("No provider configured"), "provider");
        assert_eq!(reason_of("Internal error: /Users/me/project"), "unknown");
    }

    #[test]
    fn turn_finished_tells_requested_turbo_from_active() {
        use crate::chat::calls::context::tests::{bot, hub};

        let hub = hub();
        let cfg = bot("b-turbo", "Turbo", "/nowhere");
        let base = TurnEnd {
            outcome: TurnOutcome::Done,
            stop_reason: "end_turn",
            failure: None,
            source: TurnSource::User,
            work: "bot",
            ms: 1000,
            context_bytes: 0,
            reminders: 0,
            patches: 0,
            refusal_mentions_limit: false,
            end_turn_mentions_limit: false,
            adapter: None,
            turbo: TurboTurn::Active,
            cache: None,
            rebased: None,
        };
        turn_finished(&hub, &cfg, base);
        turn_finished(
            &hub,
            &cfg,
            TurnEnd {
                outcome: TurnOutcome::Failed,
                stop_reason: "start_failed",
                failure: Some(&anyhow::anyhow!("secret path")),
                turbo: TurboTurn::Requested,
                ..base
            },
        );
        turn_finished(&hub, &cfg, TurnEnd { turbo: TurboTurn::Off, ..base });

        let events = hub.analytics.take_events();
        assert_eq!(events.len(), 3);
        assert_eq!(
            (&events[0]["properties"]["turbo"], &events[0]["properties"]["turbo_requested"]),
            (&json!(true), &json!(true))
        );
        assert_eq!(
            (
                &events[1]["properties"]["turbo"],
                &events[1]["properties"]["turbo_requested"],
                &events[1]["properties"]["stop_reason"]
            ),
            (&json!(false), &json!(true), &json!("start_failed"))
        );
        assert!(events[2]["properties"].get("turbo").is_none());
        assert!(events[2]["properties"].get("turbo_requested").is_none());
    }

    #[test]
    fn turn_finished_reports_unrecognized_end_turn_limit_notice_only_when_true() {
        use crate::chat::calls::context::tests::{bot, hub};

        let hub = hub();
        let cfg = BotConfig { backend: "antigravity".into(), ..bot("b-agy", "Agy", "/nowhere") };
        let base = TurnEnd {
            outcome: TurnOutcome::Done,
            stop_reason: "end_turn",
            failure: None,
            source: TurnSource::User,
            work: "bot",
            ms: 1000,
            context_bytes: 0,
            reminders: 0,
            patches: 0,
            refusal_mentions_limit: false,
            end_turn_mentions_limit: false,
            adapter: Some("Antigravity ACP Server"),
            turbo: TurboTurn::Off,
            cache: None,
            rebased: None,
        };
        turn_finished(&hub, &cfg, base);
        turn_finished(&hub, &cfg, TurnEnd { end_turn_mentions_limit: true, ..base });

        let events = hub.analytics.take_events();
        assert_eq!(events.len(), 2);
        assert!(events[0]["properties"].get("end_turn_mentions_limit").is_none());
        assert_eq!(events[1]["properties"]["end_turn_mentions_limit"], json!(true));
    }
}
