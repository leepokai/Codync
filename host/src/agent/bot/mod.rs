//! One actor per bot. It owns the bot's ACP process and session, runs turns one
//! at a time, and maps ACP `session/update`s onto transcript entries.
//!
//! Chat model (from Grok Bot): the chat only shows user messages, the *final*
//! agent message of each turn, permission cards and notices. Narration between
//! tool calls, thoughts, tool calls and plans are trace entries shown in the
//! "full conversation" sheet, and surface live as the activity line and the
//! working steps a chat unfolds.
//!
//! Context (from Grok Bot too): the bot's instructions and memory are a frozen
//! snapshot per session and compaction epoch (`context`), finished turns feed
//! its dreaming (`memory`), messages sent while it works are folded into
//! its next turn, and a turn cut off by a host restart is resumed.
//!
//! Lanes: besides its own chat, a bot talks in group chats, from its group chat for each
//! group (an actor of its own, writing to the group's transcript; see `group::chats`). A
//! workflow step talks in its chat from a session of its own (see `session`).

mod adopt;
mod background_tasks;
mod background_work;
mod cmd;
mod codex_section;
mod commands;
mod compaction;
mod decisions;
mod elicitations;
mod fallback;
mod fast_mode;
mod files;
mod fork;
mod held;
mod inflight;
mod launch;
mod lifecycle;
mod modes;
mod opencode_logins;
mod queue;
pub(crate) mod race_gate;
mod recall;
mod rewind;
mod session;
mod sign_in;
mod steer;
mod tool_entry;
mod tool_input;
pub(crate) mod tool_label;
mod turn;
mod updates;

use cmd::{Admitted, HostTurn, Queued};
pub use cmd::{Cmd, StartedBy};
use codync_agent::mcp_names::Renamed;
pub use commands::{
    CommandSource, NamedSkills, listed as agent_commands, listed_skills as agent_skills,
    remark_saved as remark_agent_skills,
};
pub use compaction::{agents_own_size, offers_threshold};
pub(crate) use fallback::{context_window, kept_step, leave_fallback, on_fallback, owe_move, owe_switch};
use inflight::Inflight;
pub(crate) use inflight::{forget_running_turn, resumable};
pub(crate) use launch::{
    Background, launch_commands, resolve_candidate, select_model, start_agent, start_first, system_prompt,
};
pub(crate) use modes::{antigravity_cli_usable, mode_request};
pub(crate) use recall::sweep_loop as recall_sweep_loop;
pub use recall::{RecallAsk, RecallRefused, RecallVia, Recalled};
pub use rewind::{Rewound, point as rewind_point};
pub(crate) use updates::permission_card;

use crate::agent::shim::{Kept, Unkept};
use crate::chat::context::{Identity, Snapshot};
use crate::chat::group::GroupTurn;
use crate::chat::memory;
use crate::hub::{BotStatus, Hub};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow};
use codync_agent::acp::{self, Acp, Capabilities, Incoming};
use codync_agent::config::FastModeSupport;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::mpsc;

/// How a notice renders in the chat (wire values: `info` / `error`).
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeStyle {
    Info,
    Error,
}

pub struct BotHandle {
    pub tx: mpsc::UnboundedSender<Cmd>,
    /// The actor task; it kills its agent process on the way out.
    pub task: tokio::task::JoinHandle<()>,
}

fn owner_paused(hub: &Hub, cfg: &BotConfig) -> bool {
    let owner = cfg.owner();
    hub.paused(owner) || hub.pause.blocked(owner)
}

/// The pause flag and the active run ids, read together. The caller holds the pause transition for this
/// whole read: the flag at one instant and the ids at another would cancel a run admitted in between,
/// or spare one that was already active. A thread has no runs of its own, so its pair is the flag and
/// an empty list, with no second read.
pub(crate) fn startup_pair(hub: &Hub, cfg: &BotConfig) -> (bool, Vec<String>) {
    let was_paused = owner_paused(hub, cfg);
    let runs = if was_paused && !cfg.is_thread() { hub.routines.active_ids(&cfg.id) } else { Vec::new() };
    (was_paused, runs)
}

/// The pause pair of a thread that starts now: its owner's flag at this instant, and no runs. A thread has no runs of
/// its own, so the transition that keeps a bot's flag and ids one read buys nothing here; a caller that already holds
/// the work box's lock must not take it, and `update_bot` holds the transition before that box.
pub(crate) fn startup_flag(hub: &Hub, cfg: &BotConfig) -> (bool, Vec<String>) {
    (owner_paused(hub, cfg), Vec::new())
}

/// `startup` is `(was_paused, active run ids)` from [`startup_pair`], already captured by the caller.
/// This does not take the pause transition. The scheduler holds that mutex across the admission that
/// reaches here, and `std::sync::Mutex` is not reentrant.
pub fn spawn(hub: Arc<Hub>, base: BotConfig, startup: (bool, Vec<String>)) -> BotHandle {
    let (tx, rx) = mpsc::unbounded_channel();
    let session_id = hub.store.bot(&base.id).ok().flatten().and_then(|b| b.session_id);
    // The agent its main session runs on: one of its fallbacks, if it was on one when the host stopped.
    let cfg = fallback::resume_step(&hub, &base);
    let interrupted = resumable(&hub.store, &cfg.id).then(|| Lane::main(&cfg.id));
    if interrupted.is_some()
        && Inflight::load(&hub.store, &cfg.id)
            .is_some_and(|turn| crate::agent::fallback::resend::told_since(&hub.store, &cfg.id, turn.started))
    {
        crate::analytics::resend(&hub, crate::analytics::Resend::ResumedToo);
    }
    let kept = hub.adoptions.take(&hub.store, &cfg.id);
    // A thread's chat is its bot's own work, not the user's words: only the bot dreams, over its own chat.
    let dreamer =
        if cfg.is_thread() { mpsc::unbounded_channel().0 } else { memory::spawn_dreamer(hub.clone(), cfg.id.clone()) };
    let lane = Lane::main(&cfg.id);
    let fast_support = FastModeSupport::from_stored(hub.store.kv_get(&fast_mode::stored_key(&cfg.id)).as_deref());
    let support = fast_support.clone();
    hub.set_runtime(&cfg.id, |r| r.fast_mode = support);
    let mut versions = crate::agent::versions::Saves::default();
    versions.ready(&hub, &base);
    // `startup` was read under one pause transition by the caller. Reading the ids again here, or later
    // inside `run`, would cancel a routine admitted after a resume that landed before the task started.
    // `run` decides from this pair, not from the flag or the run list it would see later.
    let turn_epoch = if !startup.0 && interrupted.is_some() && kept.as_ref().is_some_and(|kept| kept.prompt.is_some()) {
        let generation = hub.pause.generation(cfg.owner());
        (!generation.blocked).then_some(generation.epoch)
    } else {
        None
    };
    let actor = Actor {
        hub,
        base,
        cfg,
        conn: None,
        session_id,
        run_sessions: HashMap::new(),
        lane,
        turn_session: None,
        active_group: None,
        active_workflow: None,
        routine_deadline: None,
        routine_timed_out: false,
        session_fresh: false,
        model_moved: false,
        fork_failed: false,
        unfiled: codex_section::Unfiled::default(),
        profile_resend: HashSet::new(),
        compacting: None,
        raw_prompt: false,
        handoff: None,
        compaction_notice: None,
        dreamer,
        turn_text: None,
        versions,
        turn_entries: Vec::new(),
        turn_all_entries: Vec::new(),
        turn_call: None,
        turn_memory_revision: String::new(),
        told: None,
        turn_reminders: 0,
        turn_context_bytes: 0,
        announce: None,
        first_prompt: None,
        turn: None,
        turn_epoch,
        queue: VecDeque::new(),
        steers_in_flight: HashMap::new(),
        held_done: None,
        joined_failure: None,
        task_source: crate::chat::work::Source::Bot,
        turn_carried: None,
        reply_hops: None,
        host_turn: None,
        question: None,
        reports: Vec::new(),
        prompt_call: None,
        seg: Seg::None,
        tools: HashMap::new(),
        detached_before: None,
        agent_turn: None,
        done_tx: None,
        plan_entry: None,
        last_text: None,
        turn_notes: Vec::new(),
        sent: Vec::new(),
        reacted: Reacted::No,
        joined: false,
        unheard: Vec::new(),
        files: files::FileShares::default(),
        perms: HashMap::new(),
        asked: HashMap::new(),
        open_card: None,
        stop_requested: false,
        stopped_for_message: false,
        cancel_deadline: None,
        heard: Instant::now(),
        exit_tail: None,
        agent_error: None,
        agent_text: String::new(),
        refusal_mentions_limit: false,
        restart_before_turn: false,
        restart_when_free: false,
        restart_after_turn: false,
        fast_support,
        idle_checked: Instant::now(),
        own_turn_due: None,
        detached_checked: Instant::now(),
        relay: fallback::Relay::default(),
        prompt_id: None,
        prompt_sent: None,
        turn_turbo: false,
        rewinding: None,
    };
    let task = tokio::spawn(actor.run(rx, interrupted, kept, startup.0, startup.1));
    BotHandle { tx, task }
}

/// How the bot's instructions (identity and memory) reach the agent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Instructions {
    /// Claude's adapter: `_meta.systemPrompt`, swapped in by loading the session again.
    ClaudeMeta,
    /// ACP `systemPrompt` (append), which the agent keeps across compaction.
    SystemPrompt,
    /// A `<bot_profile>` block before the first message, sent again after a compaction.
    FirstMessage,
}

/// Which adapter answered `initialize`, where Codync treats it apart from the others (Codex's `/compact` keep-list is
/// in `CODEX_CONFIG`).
pub(crate) use codync_agent::acp::Adapter;

/// Whether a turn checks that Codync's MCP servers still run under the agent: OpenCode 2.x drops them from its
/// sessions once it has been idle a while (#508, `Actor::servers_dropped`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ServerWatch {
    /// The agent keeps them.
    Off,
    /// Not seen under this process yet, so their absence says nothing: they may run elsewhere, or never have started.
    Unseen,
    /// Seen running under it: once none does, the agent dropped them.
    Seen,
}

pub(crate) struct Conn {
    pub(crate) acp: Arc<Acp>,
    pub(crate) rx: mpsc::UnboundedReceiver<Incoming>,
    /// Its `initialize` answer, and the command it runs as: what a later host needs to take it over (`adopt`).
    init: Value,
    command: String,
    /// True when this process was started with Antigravity's `--dangerously-skip-permissions` flag.
    pub(crate) turbo: bool,
    /// What the agent said it can do with sessions besides creating them. A reopened session's replay is thrown away
    /// (`drop_replay`), as the host keeps the chat itself.
    sessions: Capabilities,
    servers: ServerWatch,
    /// Sessions already created or loaded in this process, and when each was last used (or when work
    /// its agent ran in the background last ended: `idle_from_now`).
    loaded: HashMap<String, Instant>,
    /// A finished thread turn's session it couldn't close is still open, with its MCP servers (`release_spent`).
    spent: bool,
    /// An idle stop was held by detached work and `agent_idle_held` sent, once per process.
    idle_held: bool,
    started: Instant,
    /// A `session/new` or `session/load` is waiting for its answer. Still set when a time limit cut it short:
    /// the agent may then open that session, tools and all, under an id the host never learns (`drop_unanswered`).
    opening: bool,
    /// Each live session's Fast mode option, as the agent last listed it.
    fast_options: HashMap<String, Value>,
    /// Each live session's modes, as the agent last listed them, and the sessions already switched to the bot's.
    modes: HashMap<String, codync_agent::modes::Modes>,
    mode_set: HashSet<String>,
    /// A session taken over from a host that didn't pass on its modes (`Kept::modes`): the agent lists them only as a
    /// session opens, so the bot's mode is asked for as it is (`Actor::sync_mode`).
    modes_unread: Option<String>,
    /// The agent reports compactions (`compaction_update`); until it does, a fall in usage stands in for them.
    reports_compaction: bool,
    /// Each session's context use and window size at its last `usage_update` that reported use (a stream's
    /// provisional zero is skipped, see `record_usage`).
    usage: HashMap<String, (u64, u64)>,
    /// Codync's MCP servers each session knows by another name (`codync_agent::mcp_names`), as it was created or loaded with.
    renamed: HashMap<String, Renamed>,
    /// The login profile the process runs on, which isn't removed meanwhile.
    on_profile: Option<crate::agent::login_profiles::Running>,
    /// The `CODEX_HOME` the process started with, when it isn't Codex's own default.
    codex_home: Option<String>,
    /// The locked paths its sandbox can't block writes to (Linux), put back after each turn and when it ends. Some
    /// exactly when the process started in the OS sandbox (empty where the kernel blocks them).
    locks: Option<Arc<codync_sandbox::Snapshot>>,
}

impl Conn {
    /// Whether the process started in the OS sandbox: an agent a shim kept from before may not have.
    pub(crate) fn sandboxed(&self) -> bool {
        self.locks.is_some()
    }

    pub(crate) fn adapter(&self) -> Adapter {
        self.sessions.adapter
    }

    /// An OpenCode older than 2, which never ends a turn its model refused: `start_first` keeps it as a last resort.
    fn superseded(&self) -> bool {
        self.sessions.never_ends_refused_turns()
    }

    pub(crate) fn deletes_sessions(&self) -> bool {
        self.sessions.delete
    }

    pub(crate) fn instructions(&self) -> Instructions {
        // Claude's adapter rebuilds the standard field without the `_meta` object's options, so Claude stays on it.
        if self.adapter() == Adapter::Claude {
            Instructions::ClaudeMeta
        } else if self.sessions.system_prompt {
            Instructions::SystemPrompt
        } else {
            Instructions::FirstMessage
        }
    }
}

/// What came of the bot's `react` on the user's message this turn.
#[derive(Default)]
enum Reacted {
    #[default]
    No,
    /// The emoji is on the message.
    With(String),
    /// Refused to keep reactions rare: the bot meant to answer with one, so it says nothing.
    Refused,
}

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum SegKind {
    Text,
    Thought,
}

impl SegKind {
    /// Its name in analytics (`stop_forced`'s `streaming`).
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Thought => "thought",
        }
    }
}

enum Seg {
    None,
    Open { kind: SegKind, entry_id: String, buf: String, flushed: Instant, dirty: bool },
}

struct Actor {
    hub: Arc<Hub>,
    /// The bot as the user set it up.
    ///
    /// Its `paused` is inert here: the actor reads a pause from `Pause` (or, for a thread, its owner's), never from
    /// this snapshot. `Cmd::Reconfigure` and `pause_changed` still keep the field in step so `base` stays the config
    /// the actor was last given, but nothing in the actor reads it; a future reader must not either.
    base: BotConfig,
    /// The bot as the agent it runs on now sees it: `base`, or one of its fallbacks (`agent::fallback::effective`).
    cfg: BotConfig,
    conn: Option<Conn>,
    /// The main session: the bot's own chat (a group chat's: that group's room turns).
    session_id: Option<String>,
    /// Workflow step slot -> the step's session (loaded from kv on first use).
    run_sessions: HashMap<String, String>,
    /// Where the current (or last) turn talks; entries go there.
    lane: Lane,
    /// The session the current turn prompts.
    turn_session: Option<String>,
    active_group: Option<GroupTurn>,
    active_workflow: Option<String>,
    /// The running workflow step's time limit; a thread's routine run's, for its session's setup.
    routine_deadline: Option<Instant>,
    /// The workflow step hit its time limit, and its agent was stopped.
    routine_timed_out: bool,
    /// True until the first prompt of a new ACP session has been sent.
    session_fresh: bool,
    /// The chain moved the bot to another model on its login (`settle_model`): the session it reopens next is set to
    /// that model even when the agent's answer lists none.
    model_moved: bool,
    /// A conversation chat's fork didn't open: its next session starts new.
    fork_failed: bool,
    /// The new Codex sessions that aren't in Codex's Codync section yet.
    unfiled: codex_section::Unfiled,
    /// Sessions that compacted away the `<bot_profile>` their first message carried; their next prompt carries
    /// a fresh one.
    profile_resend: HashSet<String>,
    /// The running turn is a compaction the host started (`Some(true)` while the user is away).
    compacting: Option<bool>,
    /// The next prompt goes as it is: a command such as `/compact`, with nothing put before or after it.
    raw_prompt: bool,
    /// What the next prompt carries from the conversation it starts over from.
    handoff: Option<String>,
    /// The chat line of the last compaction, which a late summary fills in.
    compaction_notice: Option<String>,
    dreamer: mpsc::UnboundedSender<memory::DreamEvent>,
    /// The user's words for this turn (None for a hidden turn or one not from the user); feeds memory.
    turn_text: Option<String>,
    /// The versions its turns save in the bot's own folder (`agent::versions`).
    versions: crate::agent::versions::Saves,
    /// The user messages this turn answers (none when it isn't the user's).
    turn_entries: Vec<String>,
    /// All entry ids passed to `start_turn` (including routine runs), so `cant_hold` can mark them failed.
    turn_all_entries: Vec<String>,
    /// The voice call this turn answers while it lasts: its replies carry it (`chat::calls`).
    turn_call: Option<String>,
    /// The memory change this turn's notice told the agent about (see `memory::change_notice`).
    turn_memory_revision: String,
    /// The paragraphs its instructions predate that this turn's prompt told, recorded once the turn went through.
    told: Option<(Snapshot, Vec<crate::chat::context::Missing>)>,
    /// How many of those it told, and the bytes the host added around the message (`turn_finished`).
    turn_reminders: usize,
    turn_context_bytes: usize,
    /// A profile update this turn carried, recorded once the agent got it.
    announce: Option<(Snapshot, Identity)>,
    /// The snapshot of a new session's first prompt, marked delivered once the agent answered it.
    first_prompt: Option<Snapshot>,
    turn: Option<i64>,
    /// The pause generation the running turn was admitted under (`start_turn`). Empty when no turn runs
    /// the check; a finished turn's value is ignored while `turn` is empty.
    turn_epoch: Option<u64>,
    queue: VecDeque<Admitted>,
    /// Queued messages handed to the agent to join the running turn, by entry id, until it answers (`steer`).
    steers_in_flight: HashMap<String, steer::InFlight>,
    /// How the running turn ended, while the agent still owes an answer to a steer (`turn_ended`).
    held_done: Option<Done>,
    /// A thread's running turn works a task that came from here (`chat::work`): a routine's run and another bot's
    /// request keep their own rules. Anything else: the bot's own.
    task_source: crate::chat::work::Source,
    /// The hold from the messages this turn handles (or restored across a restart from `Inflight`), combined with
    /// the thread's own ceiling in `hold_to_ceiling`.
    turn_carried: Option<crate::chat::team::Hold>,
    /// During a turn that takes bot replies: the hops of their chain (see `chat::team::BotReply`).
    reply_hops: Option<u8>,
    /// The running turn is one the host started, with no message of the user's (`Cmd::Prompt`, `Cmd::FollowUp`).
    host_turn: Option<HostTurn>,
    /// The thread's question the running turn is for (`HostTurn::TaskAnswer`), also while a fallback agent
    /// takes it over: a turn cut short leaves no thread waiting for an answer (`ask_chat::unheard`).
    question: Option<crate::chat::work::ask_chat::Question>,
    /// The reports the running turn answers (`HostTurn::TaskReport`), kept until it ends (`end_host_turn`).
    reports: Vec<crate::chat::work::Report>,
    /// The call the next host-started turn opens (`Cmd::Prompt`), whose replies are that call's.
    prompt_call: Option<String>,
    seg: Seg,
    tools: HashMap<String, String>,
    /// A thread's: the sessions its agent ran detached in when its task's round began, which aren't what the task
    /// leaves running (`left_running`, #634). Kept while the task goes on with what a turn left running.
    detached_before: Option<Vec<i32>>,
    /// The turn its agent began by itself while it runs (`background_tasks`).
    agent_turn: Option<background_tasks::AgentTurn>,
    /// How a turn of the agent's own that joined the running prompt failed, kept for that prompt's end.
    joined_failure: Option<anyhow::Error>,
    /// Where a turn ends (`run`'s own channel), for one the agent began by itself, which no prompt answers.
    done_tx: Option<mpsc::UnboundedSender<Done>>,
    plan_entry: Option<String>,
    /// What it wrote last this turn, since its last `send_message` or `react`.
    last_text: Option<String>,
    /// Streamed narration entries of this attempt, oldest first: read by `Actor::so_far` on a mid-turn takeover.
    turn_notes: Vec<String>,
    /// Messages the bot sent the user this turn (`send_message`); none: its last text is the reply.
    sent: Vec<String>,
    /// The bot's `react` this turn; with no message sent, it is the reply.
    reacted: Reacted,
    /// A steered message joined this turn: its last text is a reply even after a `send_message` or `react`.
    // ponytail: the host can't tell which message a send answered, so a closing note after one shows too; a bubble too
    // many beats a reply lost.
    joined: bool,
    /// Messages that joined this turn (`steer`) with nothing from the agent since: a turn its agent then cancels on its
    /// own drops them (Codex, on a refused card), so they go out again (`requeue_unheard`).
    // ponytail: any text or tool call counts as the agent's word on them, so a card from the step already under way when
    // one joined, refused, still drops it; ACP doesn't say which step read the message.
    unheard: Vec<Admitted>,
    files: files::FileShares,
    /// permission entry id -> who waits for the answer
    perms: HashMap<String, updates::Answer>,
    /// Decision card id -> the agent's own question (`elicitations`) waiting for this turn's choice.
    asked: HashMap<String, decisions::Asked>,
    /// `request_decision`'s card, open until the user answers: their press or next message becomes the asker's next
    /// message.
    open_card: Option<decisions::OpenCard>,
    stop_requested: bool,
    /// Send now stopped the turn for a waiting message (`steer`): that message going out says so, not a `Stopped.`
    /// line drawn under it.
    stopped_for_message: bool,
    /// A cancelled turn still running past this stops its agent process.
    cancel_deadline: Option<Instant>,
    /// When the agent last sent an update, or the turn began.
    heard: Instant,
    /// Last stderr lines of an agent process that just exited.
    exit_tail: Option<String>,
    /// The error the agent said its turn ended in while answering it as a success (pi, `codync_agent::pi::turn_result`).
    agent_error: Option<String>,
    /// The opening of the text the agent streamed this turn (`updates::AGENT_TEXT_KEPT`), so a refusal that opens
    /// with a limit notice can be told from a real one.
    agent_text: String,
    /// The turn ended in a refusal that stayed one though its text names a limit (`turn_finished`).
    refusal_mentions_limit: bool,
    /// The agent's process is stale (its tools changed, or the grants or sign-in it started with are gone): a new one
    /// starts before the next turn, which reopens its session. An agent that can't reopen one keeps its process.
    restart_before_turn: bool,
    /// The agent was taken over from the last host (`adopt`), which set it up: as `restart_before_turn`, unless it runs
    /// work in the background then, which a restart would end; the turn after checks again.
    restart_when_free: bool,
    /// A change that restarts the agent (`restart_agent`) came during a turn: it restarts once the turn ends.
    restart_after_turn: bool,
    /// What the agent says about Fast mode; clients see it in the bot's runtime.
    fast_support: FastModeSupport,
    /// When idle sessions and agents were last looked for.
    idle_checked: Instant,
    /// Work its agent reported running in the background ended with nothing else left: when the thread is asked for its
    /// report unless the agent begins a turn by itself first (`background_tasks::own_turn_wait`).
    own_turn_due: Option<Instant>,
    /// When what a thread left running detached was last looked for (`background_work::tend_detached`).
    detached_checked: Instant,
    /// The running turn's place in the fallback chain (see `fallback`).
    relay: fallback::Relay,
    /// The running turn's `session/prompt`, which a later host can wait on in its place (`adopt`).
    prompt_id: Option<i64>,
    /// When this host sent that prompt (`None` for one it took over).
    prompt_sent: Option<SystemTime>,
    /// Whether the running turn's chosen process carried Antigravity's Turbo launch flag, kept even if that process
    /// exits or is force-stopped before `report_turn`.
    turn_turbo: bool,
    /// A rewind waiting for the running turn to end (`rewind`).
    rewinding: Option<rewind::Pending>,
}

type Done = Result<Value>;

impl Actor {
    /// The connected adapter's `agentInfo.name`, as analytics events name it.
    fn adapter_name(&self) -> Option<&str> {
        self.conn.as_ref().and_then(|c| c.sessions.name.as_deref())
    }

    /// The running turn is over, with every steer answered (`turn_ended`): it finishes or goes on with the next agent.
    async fn on_turn_done(&mut self, done: Done, done_tx: &mpsc::UnboundedSender<Done>) {
        self.restore_locked().await;
        // Updates sent before the prompt response are already queued; apply them first.
        // That includes the text the refusal check below reads (`chat::oneshot` does the same).
        while let Some(inc) = self.conn.as_mut().and_then(|c| c.rx.try_recv().ok()) {
            match inc {
                // No agent ends a turn it waits on: a request queued here is for work after it.
                Incoming::Request(request) => self.answer_outside_turn(request).await,
                inc => self.on_incoming(Some(inc)).await,
            }
        }
        // One of those began a turn of the agent's own: this one goes on with it (`turn_ended`).
        if self.agent_turn.is_some() {
            self.held_done = Some(done);
            return;
        }
        // A refusal that streamed a limit notice is the fallback chain's limit error, not a decline.
        let text = std::mem::take(&mut self.agent_text);
        let done = done.and_then(|result| acp::refusal::prompt_result(result, &text));
        self.refusal_mentions_limit =
            done.as_ref().is_ok_and(|r| r["stopReason"] == "refusal") && acp::refusal::mentions_limit(&text);
        let done = background_tasks::joined_end(done, self.joined_failure.take());
        let done = codync_agent::pi::turn_result(done, self.agent_error.take());
        // A pause can be saved, and a resume can reopen admission, before this failure is retried.
        race_gate::wait("before_fallback").await;
        if let Err(error) = &done
            && self.fall_back(error, done_tx).await
        {
            return;
        }
        let session = self.turn_session.clone();
        let failed = done.as_ref().is_err_and(acp::may_end_session);
        let left = self.left_running(&done).await;
        if self.finish_turn(&done, left.as_ref()) {
            // Its task waits on what it left running, in this session and this agent: nothing of either goes.
            return self.next_in_queue(done_tx).await;
        }
        match session {
            // A thread's session is spent with its turn; a task that follows reopens it. A group chat keeps its
            // agent for the room's next turn, as a bot does for its chat.
            Some(sid) if self.cfg.in_box() => self.release_spent(&sid).await,
            Some(sid) if failed => self.close_reopenable(&sid).await,
            _ => {}
        }
        self.stop_spent().await;
        // Queued work starts here, before any pause or resume still sitting in the command channel.
        race_gate::wait("before_next_in_queue").await;
        self.next_in_queue(done_tx).await;
    }

    /// `interrupted`: the previous host process stopped a turn in the bot's chat; resume it first. `kept`: it left
    /// that turn running in the agent's shim, to take over instead. `was_paused` and `paused_runs` were read
    /// together by whoever spawned this actor, before this task ran.
    async fn run(
        mut self,
        mut rx: mpsc::UnboundedReceiver<Cmd>,
        interrupted: Option<Lane>,
        kept: Option<Kept>,
        was_paused: bool,
        paused_runs: Vec<String>,
    ) {
        // The gate only lets a test hold the gap after that read and before this branch. The branch does not
        // read `paused()` again: a resume in the gap must not reopen cut-off work, and must not change the ids.
        race_gate::wait("before_startup_pause_read").await;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel::<Done>();
        self.done_tx = Some(done_tx.clone());
        let mut flush_tick = tokio::time::interval(Duration::from_millis(300));
        if was_paused {
            // Paused while the host was down: nothing resumes now (that would spend). A thread's cut-off task is
            // settled here: one of the bot's own waits again and starts only after an explicit resume, while it ends
            // as interrupted. The bot's own run that was going says interrupted, and the runs captured with the pause
            // flag are cancelled. A run admitted after the resume is not one.
            //
            // A routine run left in the chat is no longer resumed (`routines::from_the_chat` settled it as a box
            // run that lost its thread), so there is none to end here.
            self.set_inflight(false);
            if self.cfg.is_thread() {
                self.turn_over(crate::chat::work::Outcome::Failed(
                    crate::chat::work::Failure::Restart,
                    crate::chat::work::CUT_OFF.into(),
                ));
            } else if let Err(error) = self.hub.routines.cancel_ids_for_pause(&self.hub.store, &paused_runs) {
                // A run that came due while the host was down can still schedule a retry in the instant a pause is
                // being saved: retry creation and this cancellation are not one transaction, so that retry can outlive
                // the ids captured with the flag. It spends nothing while the bot is paused (the scheduler refuses a
                // paused bot) and the next pause or resume ends it; closing it properly means one transaction for both.
                tracing::error!(error = format!("{error:#}"), "couldn't cancel a paused bot's routine runs");
            }
            // The turn the previous host left in the agent's shim is not taken over either: a paused bot starts
            // nothing, so what it kept is let go as a turn nobody resumed.
            if let Some(kept) = &kept {
                self.drop_kept(kept, Unkept::NotResumed).await;
            }
        } else if let Some(lane) = interrupted {
            self.take_over(lane, kept, &done_tx).await;
        } else if let Some(kept) = kept.as_ref().filter(|kept| kept.prompt.is_none()) {
            self.take_idle(kept).await;
        } else if let Some(kept) = &kept {
            self.drop_kept(kept, Unkept::NotResumed).await;
        }
        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    let Some(cmd) = cmd else { break };
                    // A command the actor has read, before it acts on it: a test holds it here so a pause can
                    // close admission while the command waits, as it does when the actor is busy elsewhere.
                    race_gate::wait("before_cmd").await;
                    if !self.on_cmd(cmd, &done_tx).await { break }
                }
                Some(file) = self.files.rx.recv() => self.finish_file(file),
                inc = recv_incoming(&mut self.conn) => self.on_incoming(inc).await,
                Some(done) = done_rx.recv() => self.turn_ended(done, &done_tx).await,
                _ = flush_tick.tick() => {
                    self.flush(false);
                    // The agent's shim holds only what this host hasn't handled yet.
                    if let Some(conn) = &self.conn {
                        conn.acp.ack(&conn.rx).await;
                    }
                    self.expire_abandoned().await;
                    if self.active_workflow.is_some() && self.turn.is_some() && self.routine_deadline.is_some_and(|deadline| Instant::now() >= deadline) && !self.routine_timed_out {
                        self.routine_timed_out = true;
                        self.stop_requested = true;
                        self.kill_agent().await;
                    }
                    // The agent ignored the cancel: stop its process so the bot is free again.
                    if self.turn.is_some() && self.cancel_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        self.cancel_deadline = None;
                        self.report_stop_forced();
                        self.kill_agent().await;
                    }
                    self.tend_own_turn();
                    self.tend_detached().await;
                    self.release_idle().await;
                    // The idle check may have queued a compaction.
                    if self.turn.is_none() && !self.queue.is_empty() {
                        self.next_in_queue(&done_tx).await;
                    }
                },
            }
        }
        // First: what is let go below (its cards' requests) mustn't reach an agent that stays.
        self.leave_running().await;
        self.files.cancel();
        self.hub.end_turn(&self.cfg.id);
        self.complete_group(Err(anyhow!("bot shut down")));
        // Its cards may sit in another chat (a group's, a thread's parent's), which outlives it.
        self.expire_perms();
        if let Some(c) = self.conn.take() {
            c.acp.kill().await;
        }
        // Unless the thread runs again already: the user wrote to its thread as this actor was on its way out.
        if self.cfg.is_thread() && !self.hub.has_actor(&self.cfg.id) {
            self.hub.forget_runtime(&self.cfg.id);
        }
    }

    fn id(&self) -> String {
        self.cfg.id.clone()
    }

    /// Who the entries it writes are by: the bot itself, also in its chat in a group (the room shows who spoke).
    fn author(&self) -> &str {
        if self.cfg.is_group_chat() { self.cfg.owner() } else { &self.cfg.id }
    }

    fn set_activity(&self, a: &str) {
        if self.hub.runtime(&self.cfg.id).activity != a {
            let a = a.to_owned();
            self.hub.set_runtime(&self.cfg.id, |r| {
                if r.status == BotStatus::Working {
                    r.activity = a;
                }
            });
        }
    }

    /// The bot (or, for a thread, its bot) is paused: no turn of its starts, so nothing is spent.
    fn paused(&self) -> bool {
        owner_paused(&self.hub, &self.cfg)
    }

    /// The pause generation a turn that begins now belongs to; none when the bot is paused.
    ///
    /// A turn that begins while the pause runs records no generation: the pause's own notice, queued behind whatever
    /// began it, must not read as stale (`stale_pause_notice`) and must cancel it, and its cards are refused meanwhile
    /// (`queue::card_epoch`). A turn that begins with admission open belongs to the generation now, as a prompt's turn
    /// records at its start. Both a turn the agent begins by itself and one taken over from the last host's shim use
    /// this: either can begin in the window between a pause's save and its notice reaching the actor.
    ///
    /// One read, both halves (`Pause::generation`): the flag and the epoch read separately, a pause landing between them
    /// stamped the turn with the generation the pause had just taken, and the pause's own notice then read as stale
    /// and left the turn spending. The saved flag needs no read of its own — `update_bot` blocks before it saves, so a
    /// paused row always shows closed admission here.
    fn begun_epoch(&self) -> Option<u64> {
        let generation = self.hub.pause.generation(self.cfg.owner());
        (!generation.blocked).then_some(generation.epoch)
    }

    /// Adds an entry to the current lane, signed by this bot (a group shows who said it; a group chat signs as
    /// its bot).
    fn add(&self, kind: EntryKind, turn: i64, mut data: Value) -> Option<Entry> {
        data["author"] = self.author().into();
        if let (EntryKind::Agent, Some(call)) = (kind, &self.turn_call) {
            data["call"] = call.clone().into();
        }
        self.hub.add_entry(&self.lane, kind, turn, &data)
    }

    /// A notice in the running turn's lane (or the bot's own chat between turns).
    fn notice(&self, text: &str, style: NoticeStyle) {
        self.notice_data(json!({"text": text, "style": style}));
    }

    /// `notice` with more fields than its text and style.
    fn notice_data(&self, data: Value) {
        let Some(turn) = self.turn else {
            self.add_between_turns(EntryKind::Notice, &data);
            return;
        };
        self.add(EntryKind::Notice, turn, data);
    }

    /// An entry while no turn runs: in the bot's own chat, numbered with its latest turn.
    fn add_between_turns(&self, kind: EntryKind, data: &Value) -> Option<Entry> {
        self.hub.add_entry(&Lane::main(&self.cfg.id), kind, self.hub.store.max_turn(&self.cfg.id), data)
    }
}

/// Told to a bot whose turn the previous host process cut off (Grok Bot's upgrade resume).
const RESUME_PROMPT: &str = "Codync restarted on this computer and interrupted you mid-turn. You've been resumed with your full conversation intact. Continue exactly where you left off and finish what you were doing. If your previous step already completed an action, do NOT repeat it — just carry on from there.";

/// Shown in a paused bot's chat when a message of the user's reaches it: nothing runs until it is resumed.
const PAUSED_NOTICE: &str = "This bot is paused. Resume it to respond.";
/// A turn whose setup outlived the start of a pause: no prompt was written, so it ends as a paused start.
const PAUSED_BEFORE_PROMPT: &str = "the bot was paused before its turn began";

/// How long a cancelled turn may take to wind down before its agent process is stopped.
const CANCEL_GRACE: Duration = Duration::from_secs(15);

async fn recv_incoming(conn: &mut Option<Conn>) -> Option<Incoming> {
    match conn {
        Some(c) => c.rx.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod startup_tests {
    use super::startup_pair;
    use crate::chat::calls::context::tests::{bot, hub};
    use serde_json::json;

    fn run_status(hub: &crate::hub::Hub, id: &str) -> String {
        hub.routines.list("b1")["runs"]
            .as_array()
            .and_then(|runs| runs.iter().find(|run| run["id"] == id))
            .and_then(|run| run["status"].as_str())
            .unwrap_or("")
            .to_owned()
    }

    /// The ids read with the pause flag are the ones a paused startup cancels. A run admitted after that
    /// read is not one of them. This is the pair `Actor::run` passes to `cancel_ids_for_pause`.
    #[test]
    fn startup_cancels_exactly_the_ids_read_with_the_pause_flag() {
        let hub = hub();
        let cfg = crate::store::BotConfig { paused: true, ..bot("b1", "Mika", "/tmp") };
        hub.store.save_bot(&cfg).expect("saved");
        let saved = hub
            .routines
            .save(&hub, "b1", &json!({"name": "Check", "instruction": "x", "triggers": [{"type": "webhook"}]}))
            .expect("routine");
        let routine = saved["routine"]["id"].as_str().expect("id");
        let enqueue = |mark: &str| {
            hub.routines.enqueue(&hub.store, "b1", routine, json!({"source": mark}), None, true).expect("queued")["run"]
                ["id"]
                .as_str()
                .expect("run id")
                .to_owned()
        };
        let first = enqueue("first");
        let second = enqueue("second");
        let startup = {
            let _transition = hub.pause.transition();
            startup_pair(&hub, &cfg)
        };
        let later = enqueue("later");
        assert!(startup.0, "the flag and the ids are one read, and the bot was paused");
        let mut ids = startup.1.clone();
        ids.sort();
        let mut expected = vec![first.clone(), second.clone()];
        expected.sort();
        assert_eq!(ids, expected, "a run admitted after the read is not in the snapshot");
        hub.routines.cancel_ids_for_pause(&hub.store, &startup.1).expect("cancel");
        assert_eq!(run_status(&hub, &first), "cancelled");
        assert_eq!(run_status(&hub, &second), "cancelled");
        assert_eq!(run_status(&hub, &later), "pending");
    }
}

#[cfg(all(test, unix))]
pub(crate) mod test_support {
    use super::{Actor, Conn, Lane, Seg};
    use crate::hub::Hub;
    use crate::store::BotConfig;
    use codync_agent::backends::TestSearchPath;
    use codync_agent::turbo::SKIP_PERMISSIONS;
    use codync_network::Access;
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use tokio::sync::mpsc;

    /// An isolated ACP subprocess standing in for `agy acp`: it records its pid, launch flag, every method and
    /// every session id, so a restricted prompt reaching an unrestricted process is visible in `calls.jsonl`.
    pub(crate) struct TurboFixture {
        pub(in crate::agent::bot) actor: Actor,
        pub log: PathBuf,
        search_path: Option<TestSearchPath>,
        _running: Option<crate::agent::login_profiles::Running>,
    }

    impl TurboFixture {
        /// The search-path override is global, so a test that starts a second fixture must release the first one's.
        pub(crate) fn release_search_path(&mut self) {
            self.search_path.take();
        }
    }

    /// The session id every fixture process uses; a reopened session must keep it.
    pub(crate) const SID: &str = "turbo-fixture-session";

    pub(crate) fn turbo_cfg(id: &str, cwd: &Path, thread_of: Option<&str>, plan: bool) -> BotConfig {
        let mut cfg = crate::chat::calls::context::tests::bot(id, "Turbo", &cwd.to_string_lossy());
        cfg.backend = "antigravity".into();
        cfg.command = None;
        cfg.mode = Some(codync_agent::modes::BYPASS.into());
        cfg.thread_of = thread_of.map(str::to_owned);
        cfg.plan = plan;
        cfg
    }

    fn write_fixture(dir: &Path, log: &Path) {
        let script = dir.join("turbo_acp.py");
        let agy = dir.join(if cfg!(windows) { "agy.cmd" } else { "agy" });
        let body = format!(
            r#"import json, os, sys
log = {log:?}
turbo = "--dangerously-skip-permissions" in sys.argv
def send(value):
    print(json.dumps({{"jsonrpc": "2.0", **value}}), flush=True)
def note(method, params):
    with open(log, "a", encoding="utf-8") as f:
        f.write(json.dumps({{"method": method, "params": params, "turbo": turbo,
                             "pid": os.getpid()}}) + "\n")
for line in sys.stdin:
    msg = json.loads(line)
    method, rid = msg.get("method"), msg.get("id")
    if rid is None:
        continue
    params = msg.get("params", {{}})
    note(method, params)
    if method == "initialize":
        # Build the result in pieces: deeply nested brace counts in one print call are easy to get wrong.
        caps = {{"loadSession": True, "sessionCapabilities": {{"resume": {{}}, "close": {{}}, "load": {{}}, "list": {{}}}}}}
        info = {{"name": "Antigravity ACP Server", "version": "1.5.25"}}
        response = {{"protocolVersion": 1, "agentCapabilities": caps, "agentInfo": info}}
        send({{"id": rid, "result": response}})
    elif method in ("session/new", "session/load", "session/resume"):
        # The fixture's session id is fixed; every process uses it so a reopen can be checked.
        modes = {{"currentModeId": "default", "availableModes": [{{"id": "default", "name": "Default"}},
            {{"id": "auto", "name": "Auto"}}, {{"id": "plan", "name": "Plan"}}]}}
        send({{"id": rid, "result": {{"sessionId": "{sid}", "modes": modes}}}})
    elif method in ("session/set_mode", "session/set_config_option"):
        send({{"id": rid, "result": {{}}}})
    elif method == "session/prompt":
        update = {{"sessionId": "{sid}", "update": {{"sessionUpdate": "agent_message_chunk",
            "content": {{"type": "text", "text": "done"}}}}}}
        send({{"method": "session/update", "params": update}})
        send({{"id": rid, "result": {{"stopReason": "end_turn"}}}})
    else:
        send({{"id": rid, "result": {{}}}})
"#,
            log = log.display(),
            sid = SID,
        );
        std::fs::write(&script, body).expect("write the ACP fixture");
        #[cfg(windows)]
        {
            std::fs::write(
                &agy,
                format!(
                    "@echo off\r\nif \"%1\"==\"--version\" (echo 1.5.25 & exit /b 0)\r\npython -X utf8 -u \"{}\" %*\r\n",
                    script.display()
                ),
            )
            .expect("write the agy stub");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::write(
                &agy,
                format!(
                    "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.5.25; exit 0; fi\nexec python3 -X utf8 -u '{}' \"$@\"\n",
                    script.display()
                ),
            )
            .expect("write the agy stub");
            for path in [&script, &agy] {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod ACP fixture");
            }
        }
    }

    /// Builds an actor whose current process has Turbo when asked; `None` starts it with no process yet, as an
    /// idle bot is when the next turn reaches it.
    pub(crate) async fn turbo_test_actor(
        hub: Arc<Hub>,
        mut cfg: BotConfig,
        dir: &Path,
        access: Access,
        turbo: Option<bool>,
    ) -> TurboFixture {
        std::fs::create_dir_all(dir).expect("create the fixture folder");
        let log = dir.join("calls.jsonl");
        write_fixture(dir, &log);
        let search_path = TestSearchPath::set(dir.to_path_buf());
        let running = crate::agent::login_profiles::hold(&hub.store, &cfg.backend, None).expect("hold login");
        let command = if cfg!(windows) {
            format!("python -X utf8 -u \"{}\"", dir.join("turbo_acp.py").display())
        } else {
            format!("python3 -X utf8 -u '{}'", dir.join("turbo_acp.py").display())
        };
        let command = if turbo == Some(true) { format!("{command} {SKIP_PERMISSIONS}") } else { command };
        let conn = if let Some(expected_turbo) = turbo {
            let (acp, rx) = codync_agent::acp::Acp::spawn(&command, &cfg.cwd, &[]).expect("ACP fixture starts");
            let init: Value = acp
                .request(
                    "initialize",
                    json!({"protocolVersion": 1, "clientInfo": {"name": "codync-test", "version": "1"}, "clientCapabilities": {}}),
                )
                .await
                .expect("initialize");
            let conn = Conn::new(acp, rx, init, &command);
            assert_eq!(conn.turbo, expected_turbo, "the fixture records the actual launch flag");
            Some(conn)
        } else {
            None
        };
        let session = conn.as_ref().map(|_| SID.to_owned());
        hub.ceilings.set(&cfg.id, access);
        cfg.connectors.clear();
        let lane = Lane::main(&cfg.id);
        let actor = Actor {
            hub: hub.clone(),
            base: cfg.clone(),
            cfg,
            conn,
            session_id: session.clone(),
            run_sessions: std::collections::HashMap::new(),
            lane,
            turn_session: session,
            active_group: None,
            active_workflow: None,
            routine_deadline: None,
            routine_timed_out: false,
            session_fresh: false,
            model_moved: false,
            fork_failed: false,
            unfiled: super::codex_section::Unfiled::default(),
            profile_resend: std::collections::HashSet::new(),
            compacting: None,
            raw_prompt: false,
            handoff: None,
            compaction_notice: None,
            dreamer: mpsc::unbounded_channel().0,
            turn_text: None,
            versions: crate::agent::versions::Saves::default(),
            turn_entries: Vec::new(),
            turn_all_entries: Vec::new(),
            turn_call: None,
            turn_memory_revision: String::new(),
            told: None,
            turn_reminders: 0,
            turn_context_bytes: 0,
            announce: None,
            first_prompt: None,
            turn: None,
            turn_epoch: None,
            queue: std::collections::VecDeque::new(),
            steers_in_flight: std::collections::HashMap::new(),
            held_done: None,
            task_source: crate::chat::work::Source::Bot,
            turn_carried: None,
            reply_hops: None,
            host_turn: None,
            question: None,
            reports: Vec::new(),
            prompt_call: None,
            seg: Seg::None,
            tools: std::collections::HashMap::new(),
            detached_before: None,
            agent_turn: None,
            joined_failure: None,
            done_tx: None,
            plan_entry: None,
            last_text: None,
            turn_notes: Vec::new(),
            sent: Vec::new(),
            reacted: super::Reacted::No,
            joined: false,
            unheard: Vec::new(),
            files: super::files::FileShares::default(),
            perms: std::collections::HashMap::new(),
            asked: std::collections::HashMap::new(),
            open_card: None,
            stop_requested: false,
            stopped_for_message: false,
            cancel_deadline: None,
            heard: std::time::Instant::now(),
            exit_tail: None,
            agent_error: None,
            agent_text: String::new(),
            refusal_mentions_limit: false,
            restart_before_turn: false,
            restart_when_free: false,
            restart_after_turn: false,
            fast_support: codync_agent::config::FastModeSupport::default(),
            idle_checked: std::time::Instant::now(),
            own_turn_due: None,
            detached_checked: std::time::Instant::now(),
            relay: super::fallback::Relay::default(),
            prompt_id: None,
            prompt_sent: None,
            turn_turbo: false,
            rewinding: None,
        };
        TurboFixture { actor, log, search_path: Some(search_path), _running: running }
    }
}
