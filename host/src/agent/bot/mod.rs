//! One actor per bot. It owns the bot's ACP process and session, runs turns one
//! at a time, and maps ACP `session/update`s onto transcript entries.
//!
//! Chat model (from Grok Bot): the chat only shows user messages, the *final*
//! agent message of each turn, permission cards and notices. Narration between
//! tool calls, thoughts, tool calls and plans are trace entries: kept but never
//! shown as messages. They surface live as the activity line and the working
//! steps a chat unfolds.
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
mod after_stop;
mod answers;
mod apply_mode;
mod approval_request;
mod background_tasks;
use background_tasks::Ending;
pub(crate) use background_tasks::OwnTurn;
mod background_work;
mod cache_ttl;
mod cmd;
mod codex_section;
mod commands;
mod compaction;
mod decisions;
mod elicitations;
mod fallback;
mod fast_mode;
mod files;
mod folder_trust;
mod fork;
mod go_on;
mod handover;
mod held;
mod held_up;
mod in_place;
mod inbox;
mod inflight;
mod kept_cards;
mod launch;
mod lifecycle;
mod model_refused;
pub(crate) use model_refused::{Picked, select_or_default};
mod modes;
mod network_cards;
pub(crate) use network_cards::NETWORK;
mod opencode_logins;
mod opened_servers;
mod opening;
pub(crate) use opening::TurnedDown;
mod own_tool;
mod queue;
mod rebase;
mod recall;
mod request_summary;
mod revive;
pub use revive::Broke;
mod rewind;
mod script_call;
pub(crate) use script_call::Scripts;
pub use script_call::Told;
mod session;
mod side_turn;
pub(crate) use side_turn::SideTurn;
mod sign_in;
mod silence;
pub use silence::WentSilent;
mod start_failure;
mod steer;
mod step_texts;
mod subagents;
mod tool_entry;
mod tool_input;
pub(crate) mod tool_label;
mod tools_change;
mod turn;
mod untold_turns;
mod updates;
pub(crate) use updates::{allows, approval_card as action_card};

pub(crate) use approval_request::card as approval_card;
pub(crate) use cache_ttl::{KnownCache, known_cache};
pub use cmd::{Cmd, Refresh};
use cmd::{HostTurn, Queued};
use codync_agent::mcp_names::Renamed;
pub use commands::{
    CommandSource, NamedSkills, listed as agent_commands, listed_skills as agent_skills, opens_with_unlisted_skill,
    remark_saved as remark_agent_skills,
};
pub(crate) use compaction::compact_command;
pub use compaction::{agents_own_size, offers_threshold};
pub(crate) use decisions::{answer_prompt, message_answer};
pub(crate) use fallback::{context_window, kept_step, leave_fallback, lost_step, on_fallback, owe_move, owe_switch};
pub use handover::{Handed, Handover, hand_over};
use inflight::Inflight;
pub(crate) use inflight::{forget_running_turn, resumable};
#[cfg(test)]
pub(crate) use inflight::{running_row, running_since};
pub(crate) use kept_cards::expire_kept_cards;
pub(crate) use launch::{
    Asks, Background, launch_commands, resolve_candidate, start_agent, start_first, system_prompt,
};
pub(crate) use modes::{
    Pick, add_turbo_flag, antigravity_cli_usable, configured_mode, mode_request, mode_waits, pick, running_mode,
    turbo_launched,
};
pub(crate) use recall::sweep_loop as recall_sweep_loop;
pub use recall::{RecallAsk, RecallRefused, RecallVia, Recalled};
pub use rewind::{Rewound, point as rewind_point};
pub use start_failure::{StartFailure, StartKind};

use crate::agent::shim::{Kept, Unkept};
use crate::chat::context::{Identity, Snapshot};
use crate::chat::group::GroupTurn;
use crate::chat::memory;
use crate::hub::{BotStatus, Hub};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow};
use codync_agent::acp::{self, Acp, Capabilities, Incoming, Request};
use codync_agent::config::FastModeSupport;
use codync_agent::events::Update;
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

pub fn spawn(hub: Arc<Hub>, base: BotConfig) -> BotHandle {
    let (tx, rx) = mpsc::unbounded_channel();
    let id = base.id.clone();
    inflight::check_restored(&hub, &id);
    let interrupted = resumable(&hub.store, &id).then(|| Lane::main(&id));
    if interrupted.is_some()
        && Inflight::load(&hub.store, &id)
            .is_some_and(|turn| crate::agent::fallback::resend::told_since(&hub.store, &id, turn.started))
    {
        crate::analytics::resend(&hub, crate::analytics::Resend::ResumedToo);
    }
    let kept = hub.adoptions.take(&id);
    // A thread's chat is its bot's own work, not the user's words: only the bot dreams, over its own chat.
    let dreamer = if base.is_thread() { mpsc::unbounded_channel().0 } else { memory::spawn_dreamer(hub.clone(), id) };
    let actor = at_rest(hub, base, Arc::new(inbox::Inbox::new(rx)), dreamer);
    let task = tokio::spawn(revive::live(Box::new(actor), interrupted, kept));
    BotHandle { tx, task }
}

/// The actor of `base`'s bot as it starts, in no turn yet: what comes to `inbox` is its work.
fn at_rest(
    hub: Arc<Hub>,
    base: BotConfig,
    inbox: Arc<inbox::Inbox>,
    dreamer: mpsc::UnboundedSender<memory::DreamEvent>,
) -> Actor {
    let row = hub.store.bot(&base.id).unwrap_or_else(|error| {
        tracing::error!(bot = %base.id, error = format!("{error:#}"), "couldn't read the bot's session; a new one begins");
        None
    });
    let session_id = row.and_then(|row| row.session_id);
    // The agent its main session runs on: one of its fallbacks, if it was on one when the host stopped.
    let cfg = fallback::resume_step(&hub, &base);
    let lane = Lane::main(&cfg.id);
    let fast_support = FastModeSupport::from_stored(hub.store.kv_get(&fast_mode::stored_key(&cfg.id)).as_deref());
    let support = fast_support.clone();
    hub.set_runtime(&cfg.id, |r| r.fast_mode = support);
    let mut versions = crate::agent::versions::Saves::default();
    versions.ready(&hub, &base);
    Actor {
        hub,
        inbox,
        base,
        cfg,
        conn: None,
        session_id,
        run_sessions: HashMap::new(),
        lane,
        turn_session: None,
        active_group: None,
        round: None,
        round_over: None,
        active_workflow: None,
        routine_deadline: None,
        routine_timed_out: false,
        session_fresh: false,
        model_moved: false,
        fork_failed: false,
        unfiled: codex_section::Unfiled::default(),
        compacted_away: HashSet::new(),
        compacting: None,
        in_place: None,
        rebase_ended: None,
        settings_waiting: false,
        ticked_at: 0,
        raw_prompt: false,
        handoff: None,
        compaction_notice: None,
        not_compacted: None,
        dreamer,
        turn_text: None,
        versions,
        turn_entries: Vec::new(),
        turn_all_entries: Vec::new(),
        turn_call: None,
        turn_memory_revision: String::new(),
        turn_told: Vec::new(),
        turn_patches: Vec::new(),
        told: None,
        turn_reminders: 0,
        turn_context_bytes: 0,
        announce: None,
        first_prompt: None,
        turn: None,
        queue: VecDeque::new(),
        steers_in_flight: HashMap::new(),
        held_done: None,
        joined_failure: None,
        task_source: crate::chat::work::Source::Bot,
        turn_carried: None,
        own_row: false,
        turn_hops: 0,
        host_turn: None,
        records: Vec::new(),
        prompt_call: None,
        seg: Seg::None,
        tools: HashMap::new(),
        step_texts: HashMap::new(),
        scripts: Scripts::default(),
        allowed: HashMap::new(),
        first_call: None,
        subagents: HashMap::new(),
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
        action_cards: HashSet::new(),
        loose_cards: HashSet::new(),
        network: Arc::default(),
        network_cards: HashMap::new(),
        kept_cards: kept_cards::KeptCards::default(),
        asked: HashMap::new(),
        open_card: None,
        asked_in_vain: false,
        stop_requested: false,
        stopped_for_message: false,
        stopped_to: None,
        goes_on: None,
        cancel_deadline: None,
        heard: Instant::now(),
        silence: silence::Silence::new(),
        exit_tail: None,
        agent_error: None,
        tools_missing: None,
        agent_text: String::new(),
        pending_limit_notice: None,
        last_chunk_unrecognized_limit: false,
        refusal_mentions_limit: false,
        end_turn_mentions_limit: false,
        restart_before_turn: false,
        restart_when_free: None,
        restart_after_turn: false,
        fast_support,
        idle_checked: Instant::now(),
        own_turn_due: None,
        own_turn_rest: None,
        ending: Ending::No,
        passed_message: 0,
        untold: untold_turns::Untold::default(),
        held_stop: None,
        own_turn_unsynced: false,
        detached_checked: Instant::now(),
        row: None,
        relay: fallback::Relay::default(),
        prompt_id: None,
        prompt_sent: None,
        turn_turbo: false,
        rewinding: None,
        start_cut: false,
    }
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

/// Why the agent starts again before the next turn that finds no work of its own in the background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FreeRestart {
    /// It was taken over from the last host (`adopt`), which set it up; no rebase runs on it before that.
    Adopted,
    /// Its session gets a larger size to compact at (`raise_compact_size`); a rebase starts it again with that too.
    LargerSize,
}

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

#[derive(codync_handoff_derive::Handoff)]
pub(crate) struct Conn {
    #[handoff(
        live = "the agent's link: its shim holds the agent, and the actor row names the shim (`Kept::socket`, `Kept::ack`)"
    )]
    pub(crate) acp: Arc<Acp>,
    #[handoff(live = "what the agent says: the shim keeps the lines the host hasn't handled and sends them again")]
    pub(crate) rx: mpsc::UnboundedReceiver<Incoming>,
    /// What it said while a turn's start waited on one of its answers; heard before the prompt goes out.
    #[handoff(live = "a turn that starts ties the agent to the host (`Tie::Opening`)")]
    early: VecDeque<Update>,
    /// Its `initialize` answer, and the command it runs as: what a later host needs to take it over (`adopt`).
    #[handoff(durable)]
    init: Value,
    #[handoff(durable)]
    command: String,
    /// True when this process was started with Antigravity's `--dangerously-skip-permissions` flag.
    #[handoff(derived = "from the command it runs as")]
    pub(crate) turbo: bool,
    /// Started with its agent's trust flag (`agent::folder_trust`): a process started before the user trusted the
    /// folder stops before the next turn, so the next one gets it.
    #[handoff(derived = "from the command it runs as")]
    pub(crate) trusted: bool,
    /// What the agent said it can do with sessions besides creating them. A reopened session's replay is thrown away
    /// (`drop_replay`), as the host keeps the chat itself.
    #[handoff(derived = "from its `initialize` answer")]
    sessions: Capabilities,
    #[handoff(derived = "from its `initialize` answer")]
    servers: ServerWatch,
    /// Sessions already created or loaded in this process, and when each was last used (or when work
    /// its agent ran in the background last ended: `idle_from_now`).
    #[handoff(derived = "the kept session, idle since its last turn (`last_turn`)")]
    loaded: HashMap<String, Instant>,
    /// A finished thread turn's session it couldn't close is still open, with its MCP servers (`release_spent`).
    #[handoff(live = "a session it couldn't close ties the agent to the host (`Tie::Restart`)")]
    spent: bool,
    /// An idle stop was held by detached work and `agent_idle_held` sent, once per process.
    #[handoff(derived = "sent once per process: a taken-over one may send it again")]
    idle_held: bool,
    /// The last turn it ended was stopped, or a compaction that didn't go through, and it has answered none since: a
    /// refusal as busy then means it lost track of that turn, or still compacts (`retry_refused_as_busy`).
    #[handoff(derived = "not handed over: a taken-over agent's refusal fails the message, as another agent's does")]
    stopped_last: bool,
    #[handoff(derived = "the kept session's last turn")]
    started: Instant,
    /// It opens a session that isn't the turn's yet. Still set when the start was cut short: the agent may then hold
    /// that session, tools and all, without the host knowing (`drop_unanswered`).
    #[handoff(live = "a session it opens ties the agent to the host (`Tie::Opening`)")]
    opening: bool,
    /// The request of a turn's start it hasn't answered. Still there when the start was cut short.
    #[handoff(live = "a turn that starts ties the agent to the host (`Tie::Opening`)")]
    unanswered: Option<opening::Unanswered>,
    /// Each live session's Fast mode option, as the agent last listed it.
    #[handoff(durable)]
    fast_options: HashMap<String, Value>,
    /// The model each live session is on, as the agent last listed it.
    #[handoff(durable)]
    current_model: HashMap<String, String>,
    /// Each live session's modes, as the agent last listed them, and the sessions already switched to the bot's.
    #[handoff(durable)]
    modes: HashMap<String, codync_agent::modes::Modes>,
    #[handoff(durable)]
    mode_set: HashSet<String>,
    /// The agent reports compactions (`compaction_update`); until it does, a fall in usage stands in for them.
    #[handoff(derived = "learned again from its next `compaction_update`")]
    reports_compaction: bool,
    /// When it began a compaction of the chat by itself, with no turn running (`Actor::agent_compacts`).
    #[handoff(derived = "its own report, whose end a taken-over agent reports too")]
    own_compaction: Option<Instant>,
    /// The pages its web searches found, which a message it sends cites by id.
    #[handoff(derived = "not handed over: a page found before it leaves its citation out, a later one is linked")]
    sources: codync_agent::native::codex::citations::Sources,
    /// Each session's context use and window size at its last `usage_update` that reported use (a stream's
    /// provisional zero is skipped, see `record_usage`).
    #[handoff(derived = "its next `usage_update`")]
    usage: HashMap<String, (u64, u64)>,
    /// Codync's MCP servers each session knows by another name (`codync_agent::mcp_names`), as it was created or loaded with.
    #[handoff(durable)]
    renamed: HashMap<String, Renamed>,
    /// The login profile the process runs on, which isn't removed meanwhile.
    #[handoff(durable)]
    on_profile: Option<crate::agent::login_profiles::Running>,
    /// The `CODEX_HOME` the process started with, when it isn't Codex's own default.
    #[handoff(derived = "not handed over: only read as a process starts")]
    codex_home: Option<String>,
    /// The locked paths its sandbox can't block writes to (Linux), put back after each turn and when it ends. Some
    /// exactly when the process started in the OS sandbox (empty where the kernel blocks them).
    #[handoff(live = "an agent with paths to put back is never handed over (`Tie::Sandbox`)")]
    locks: Option<Arc<codync_sandbox::Snapshot>>,
    /// Its only way out, where its bot's network is limited (`sandbox::Proxy`).
    #[handoff(live = "an agent that goes out through this process is never handed over (`Tie::Network`)")]
    proxy: Option<crate::sandbox::Proxy>,
    /// The sandbox, its folders and the servers' token the process started with (`sandbox::started_under`): its next
    /// turn needs the same, or starts it again.
    #[handoff(durable)]
    under: Option<String>,
}

impl Conn {
    /// Whether the process started in the OS sandbox: an agent a shim kept from before may not have.
    pub(crate) fn sandboxed(&self) -> bool {
        self.locks.is_some()
    }

    /// Whether its sandbox has locked paths it can't block writes to, which this process puts back.
    fn puts_back(&self) -> bool {
        self.locks.as_ref().is_some_and(|locks| !locks.is_empty())
    }

    /// Notes what an agent taken over from the last host started under. One in the sandbox has nothing to put back: an
    /// agent with paths to put back is never handed over.
    fn took_over(&mut self, under: Option<String>) {
        self.locks = under.as_deref().is_some_and(crate::sandbox::is_sandboxed).then(Arc::default);
        self.under = under;
    }

    pub(crate) fn adapter(&self) -> Adapter {
        self.sessions.adapter
    }

    pub(crate) fn adapter_name(&self) -> Option<&str> {
        self.sessions.name.as_deref()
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
    Open {
        kind: SegKind,
        entry_id: String,
        buf: String,
        flushed: Instant,
        dirty: bool,
        /// What comes next is of another of the agent's turns, so it starts a paragraph (`Actor::part_text`).
        parted: bool,
    },
}

/// A call the user allowed, until it ends.
struct Allowed {
    /// The entry of the card that asked.
    card: String,
    /// The end of what the call has returned since ([`request_summary::end`]).
    end: String,
}

#[derive(codync_handoff_derive::Handoff)]
struct Actor {
    #[handoff(derived = "this process's")]
    hub: Arc<Hub>,
    /// What clients, the host and the agent's tools ask of it.
    #[handoff(derived = "this process's")]
    inbox: Arc<inbox::Inbox>,
    /// The bot as the user set it up.
    #[handoff(derived = "the bot's row")]
    base: BotConfig,
    /// The bot as the agent it runs on now sees it: `base`, or one of its fallbacks (`agent::fallback::effective`).
    #[handoff(derived = "the bot's row and the fallback it ran on (`fallback::resume_step`)")]
    cfg: BotConfig,
    #[handoff(live = "the agent: its shim holds it for the next host, and the actor row names it (`Kept`)")]
    conn: Option<Conn>,
    /// The main session: the bot's own chat (a group chat's: that group's room turns).
    #[handoff(derived = "the bot's row (`bots.session_id`)")]
    session_id: Option<String>,
    /// Workflow step slot -> the step's session (loaded from kv on first use).
    #[handoff(derived = "their kv rows, read on first use")]
    run_sessions: HashMap<String, String>,
    /// Where the current (or last) turn talks; entries go there.
    #[handoff(derived = "the kept side's conversation, otherwise the bot's own chat")]
    lane: Lane,
    /// The session the current turn prompts.
    #[handoff(durable)]
    turn_session: Option<String>,
    /// It survives, as `SideTurn`.
    #[handoff(durable)]
    active_group: Option<GroupTurn>,
    /// The round this side's session is for (`chat::rounds`).
    #[handoff(derived = "none until its next turn: a round that ends before then is the one its session is for")]
    round: Option<i64>,
    /// That round is over: the session ends once no turn runs ([`Actor::end_round`]).
    #[handoff(derived = "not handed over: the next round's first turn starts a new session (`rounds::ready`)")]
    round_over: Option<i64>,
    #[handoff(live = "a workflow step ties the agent to the host (`Tie::NotResumable`, `Tie::Request`)")]
    active_workflow: Option<String>,
    /// The running workflow step's time limit; a thread's routine run's, for its session's setup.
    #[handoff(live = "a workflow step's, which ties the agent to the host")]
    routine_deadline: Option<Instant>,
    /// The workflow step hit its time limit, and its agent was stopped.
    #[handoff(live = "a workflow step's, which ties the agent to the host")]
    routine_timed_out: bool,
    /// True until the first prompt of a new ACP session has been sent.
    #[handoff(derived = "a kept session has had its first prompt")]
    session_fresh: bool,
    /// The chain moved the bot to another model on its login (`settle_model`): the session it reopens next is set to
    /// that model even when the agent's answer lists none.
    #[handoff(derived = "set as the chain moves, for the session it opens next; a kept session is open already")]
    model_moved: bool,
    /// A conversation chat's fork didn't open: its next session starts new.
    #[handoff(derived = "set as a fork fails to open; a kept session is open already")]
    fork_failed: bool,
    /// The new Codex sessions that aren't in Codex's Codync section yet.
    #[handoff(derived = "Codex's own sessions list, read again")]
    unfiled: codex_section::Unfiled,
    /// Sessions that compacted away what their first message carried (a `<bot_profile>`, a fork's note on where it
    /// is): their next prompt carries it again, after the summary.
    #[handoff(derived = "not handed over: the first message's part goes again after the session's next compaction")]
    compacted_away: HashSet<String>,
    /// The running turn is a rebase's compaction (`rebase`): the host's, or the user's own `/compact`.
    #[handoff(live = "a compaction ties the agent to the host (`Tie::Compaction`)")]
    compacting: Option<rebase::Rebase>,
    /// The compaction that runs in place, beside the work the agent runs, while no turn does (`in_place`).
    #[handoff(
        derived = "not handed over: the next host hears the rest of it as a compaction the agent runs by itself"
    )]
    in_place: Option<in_place::InPlace>,
    /// The rebase whose compaction turn just ended, and whether it went through: the agent stops and the session
    /// starts over once the turn is over (`finish_rebase`).
    #[handoff(derived = "set and read as one turn ends")]
    rebase_ended: Option<(rebase::Rebase, bool)>,
    /// A setting the agent reads only as it starts changed while its process runs (its own memory, session messaging,
    /// the size it compacts at): a warm patch for the rebase to fold in; the next start takes it either way.
    #[handoff(derived = "not handed over: a taken-over agent starts again before its next turn (`restart_when_free`)")]
    settings_waiting: bool,
    /// When the actor last ticked, by the wall clock: a gap is the computer waking (`rebase::tend_wake`).
    #[handoff(derived = "this process's clock")]
    ticked_at: i64,
    /// The next prompt goes as it is: a command such as `/compact`, with nothing put before or after it.
    #[handoff(derived = "set and read as one turn starts, before its prompt goes out (`Tie::Opening`)")]
    raw_prompt: bool,
    /// What the next prompt carries from the conversation it starts over from.
    #[handoff(derived = "kept with the turn that starts with it (`fallback.tried`) until its prompt goes out")]
    handoff: Option<String>,
    /// The chat line of the last compaction, which a late summary fills in.
    #[handoff(
        derived = "not handed over: a summary that comes after a restart isn't put in the last compaction's line"
    )]
    compaction_notice: Option<String>,
    /// What the running turn has to tell of its latest compaction, one that failed, if it ends without a word
    /// (`tell_not_compacted`).
    #[handoff(derived = "not handed over: a failure told before a restart goes unsaid")]
    not_compacted: Option<String>,
    #[handoff(derived = "this process's dreamer for the bot")]
    dreamer: mpsc::UnboundedSender<memory::DreamEvent>,
    /// The user's words for this turn (None for a hidden turn or one not from the user); feeds memory.
    #[handoff(durable)]
    turn_text: Option<String>,
    /// The versions its turns save in the bot's own folder (`agent::versions`).
    #[handoff(derived = "the bot folder's saved versions, read again")]
    versions: crate::agent::versions::Saves,
    /// The user messages this turn answers (none when it isn't the user's).
    #[handoff(durable)]
    turn_entries: Vec<String>,
    /// All entry ids passed to `start_turn` (including routine runs), so `cant_hold` can mark them failed.
    #[handoff(durable)]
    turn_all_entries: Vec<String>,
    /// The voice call this turn answers while it lasts: its replies carry it (`chat::calls`).
    #[handoff(durable)]
    turn_call: Option<String>,
    /// The memory change this turn's notice told the agent about (see `memory::change_notice`).
    #[handoff(derived = "set and read as one turn starts, before its prompt goes out (`Tie::Opening`)")]
    turn_memory_revision: String,
    /// What this turn's notes tell of the other computers and a remote folder's instructions (`remote_work::notice`):
    /// each kept as told under its key once its prompt went out.
    #[handoff(derived = "set and read as one turn starts, before its prompt goes out (`Tie::Opening`)")]
    turn_told: Vec<(String, String)>,
    /// The warm patches this turn's prompt carries, by kind (`warm_patch`, and `turn_finished`'s `patches`).
    #[handoff(derived = "not handed over: the turn's report counts none")]
    turn_patches: Vec<crate::prompt::PatchKind>,
    /// The paragraphs its instructions predate that this turn's prompt told, recorded once the turn went through.
    #[handoff(derived = "recorded once the prompt went out, before a hand-over can happen")]
    told: Option<(Snapshot, Vec<crate::chat::context::Missing>)>,
    /// How many of those it told, and the bytes the host added around the message (`turn_finished`).
    #[handoff(derived = "not handed over: the turn's report counts none")]
    turn_reminders: usize,
    #[handoff(derived = "not handed over: the turn's report counts none")]
    turn_context_bytes: usize,
    /// A profile update this turn carried, recorded once the agent got it.
    #[handoff(derived = "recorded once the prompt went out, before a hand-over can happen")]
    announce: Option<(Snapshot, Identity)>,
    /// The snapshot of a new session's first prompt, marked delivered once the agent answered it.
    #[handoff(derived = "recorded once the prompt went out, before a hand-over can happen")]
    first_prompt: Option<Snapshot>,
    #[handoff(durable)]
    turn: Option<i64>,
    #[handoff(
        derived = "the queued entries (`status: queued`), handed to the actor at start, and the owners that queue the rest again: follow-ups, `work::pick_up`, `workflows::recover`, team `restart`"
    )]
    queue: VecDeque<Queued>,
    /// Queued messages handed to the agent to join the running turn, by entry id, until it answers (`steer`).
    #[handoff(live = "a steer the agent hasn't answered ties the agent to the host (`Tie::Steer`)")]
    steers_in_flight: HashMap<String, steer::InFlight>,
    /// How the running turn ended, while the agent still owes an answer to a steer (`turn_ended`).
    #[handoff(live = "a turn's end that waits on a steer ties the agent to the host (`Tie::Steer`)")]
    held_done: Option<Done>,
    /// A thread's running turn works a task that came from here (`chat::work`): a routine's run and another bot's
    /// request keep their own rules. Anything else: the bot's own.
    #[handoff(derived = "the thread's task (`work::source_of`), read as the turn is taken over")]
    task_source: crate::chat::work::Source,
    /// The hold from the messages this turn handles (or restored across a restart from `Inflight`), combined with
    /// the thread's own ceiling in `hold_turn`.
    #[handoff(durable)]
    turn_carried: Option<crate::chat::team::Hold>,
    /// The running turn handles a message between this computer's own bots and threads (`Inflight::own_row`).
    #[handoff(durable)]
    own_row: bool,
    /// How far into its chain of bot work the turn starting or running is, for one in a chat of its own
    /// (`team::limit`).
    #[handoff(durable)]
    turn_hops: u8,
    /// The running turn is one the host started, with no message of the user's (`Cmd::Prompt`, `Cmd::FollowUp`).
    #[handoff(durable)]
    host_turn: Option<HostTurn>,
    /// What the prompt made last has of the chat's records, until its agent has it (`team::conclusion::reading`).
    #[handoff(derived = "read and noted as one turn starts; from then on its records say so")]
    records: Vec<String>,
    /// The call the next host-started turn opens (`Cmd::Prompt`), whose replies are that call's.
    #[handoff(derived = "set and read as one turn starts, before its prompt goes out (`Tie::Opening`)")]
    prompt_call: Option<String>,
    #[handoff(durable)]
    seg: Seg,
    #[handoff(durable)]
    tools: HashMap<String, String>,
    /// The running calls' arguments and output, whole, by call, for when each ends.
    #[handoff(derived = "what is kept of them beside their entries: arguments as they come, output as the host stops")]
    step_texts: HashMap<String, step_texts::Heard>,
    #[handoff(derived = "not handed over: a card that lacks its script then says it doesn't show all of it")]
    scripts: Scripts,
    /// The cards the user allowed this turn, by the call each let through: one that fails says so on its card.
    #[handoff(derived = "not handed over: a call that fails after the restart says so in its step alone")]
    allowed: HashMap<String, Allowed>,
    /// The running turn's first model call, from an agent that tells each.
    #[handoff(derived = "not handed over: without it, a turn taken over shows nothing of its cache")]
    first_call: Option<codync_agent::events::ModelCall>,
    /// The subagents whose start or end the agent said this turn, by their own id (`subagents`).
    #[handoff(
        derived = "not handed over: a call's entry names its subagent, so an end heard after the restart ends it"
    )]
    subagents: HashMap<String, subagents::Heard>,
    /// A thread's: the sessions its agent ran detached in when its task's round began, which aren't what the task
    /// leaves running (`left_running`, #634). Kept while the task goes on with what a turn left running.
    #[handoff(derived = "not handed over: a taken-over thread's turn counts all it runs detached as its own")]
    detached_before: Option<Vec<i32>>,
    /// The turn its agent began by itself while it runs (`background_tasks`).
    #[handoff(durable)]
    agent_turn: Option<background_tasks::AgentTurn>,
    /// How a turn of the agent's own that joined the running prompt failed, kept for that prompt's end.
    #[handoff(live = "while set, a turn the agent began by itself ties it to the host (`Tie::AgentTurn`)")]
    joined_failure: Option<anyhow::Error>,
    /// Where a turn ends (`run`'s own channel), for one the agent began by itself, which no prompt answers.
    #[handoff(derived = "this actor's own channel")]
    done_tx: Option<mpsc::UnboundedSender<Done>>,
    #[handoff(durable)]
    plan_entry: Option<String>,
    /// What it wrote last this turn, since its last `send_message` or `react`.
    #[handoff(durable)]
    last_text: Option<String>,
    /// Streamed narration entries of this attempt, oldest first: read by `Actor::so_far` on a mid-turn takeover.
    #[handoff(durable)]
    turn_notes: Vec<String>,
    /// Messages the bot sent the user this turn (`send_message`); none: its last text is the reply.
    #[handoff(durable)]
    sent: Vec<String>,
    /// The bot's `react` this turn; with no message sent, it is the reply.
    #[handoff(derived = "not handed over: a reaction before the restart doesn't stand in for the reply")]
    reacted: Reacted,
    /// A steered message joined this turn: its last text is a reply even after a `send_message` or `react`.
    // ponytail: the host can't tell which message a send answered, so a closing note after one shows too; a bubble too
    // many beats a reply lost.
    #[handoff(
        live = "a steer the agent hasn't answered ties it to the host (`Tie::Steer`); not handed over once answered"
    )]
    joined: bool,
    /// Messages that joined this turn (`steer`) with nothing from the agent since: a turn its agent then cancels on its
    /// own drops them (Codex, on a refused card), so they go out again (`requeue_unheard`).
    // ponytail: any text or tool call counts as the agent's word on them, so a card from the step already under way when
    // one joined, refused, still drops it; ACP doesn't say which step read the message.
    #[handoff(
        live = "a steer the agent hasn't answered ties it to the host (`Tie::Steer`); not handed over once answered"
    )]
    unheard: Vec<Queued>,
    #[handoff(derived = "not handed over: shares in progress end with the host")]
    files: files::FileShares,
    /// Permission card id -> the agent's request waiting for the user's answer.
    #[handoff(durable)]
    perms: HashMap<String, Request>,
    /// The cards of Codync's own actions this turn asked (`crate::actions`), answered on their rows.
    #[handoff(derived = "the pending stored actions of the bot (`actions::pending_of`)")]
    action_cards: HashSet<String>,
    /// Cards that wait on no turn: other computers' grant requests (`remote_work::requests`).
    #[handoff(derived = "the pending grant requests of this computer (`remote_work::requests`), which outlive turns")]
    loose_cards: HashSet<String>,
    /// What the user answered about the domains its sandboxed agent wanted to reach, for this conversation.
    #[handoff(derived = "not handed over: after a host restart the card shows again")]
    network: Arc<crate::sandbox::Answers>,
    /// Network card id -> the domain it asks about (`network_cards`).
    #[handoff(live = "an agent whose network is limited is never handed over (`Tie::Network`)")]
    network_cards: HashMap<String, String>,
    /// The cards the last host left waiting on the agent this actor took over (`kept_cards`).
    #[handoff(durable)]
    kept_cards: kept_cards::KeptCards,
    /// Decision card id -> the agent's own question (`elicitations`) waiting for this turn's choice.
    #[handoff(durable)]
    asked: HashMap<String, decisions::Asked>,
    /// `request_decision`'s card, open until the user answers: their press or next message becomes the asker's next
    /// message.
    #[handoff(derived = "the bot's open `request_decision` card in its chat (`Actor::reopen_card`)")]
    open_card: Option<decisions::OpenCard>,
    /// A rewind of its bot's chat took back the question this thread asked while its turn runs: that turn's end tells
    /// it no answer comes (`end_task`, #847).
    #[handoff(derived = "not handed over: a turn a restarted host took over ends its task with what it says")]
    asked_in_vain: bool,
    #[handoff(live = "a stop the agent hasn't answered ties it to the host and unmarks the turn (`Tie::Cancel`)")]
    stop_requested: bool,
    /// Send now stopped the turn for a waiting message (`steer`): that message going out says so, not a `Stopped.`
    /// line drawn under it.
    #[handoff(live = "set with a stop, which ties the agent to the host (`Tie::Cancel`)")]
    stopped_for_message: bool,
    /// The turn goes on after the stop that is under way, as this says (`go_on`).
    #[handoff(live = "set with a stop, which ties the agent to the host (`Tie::Cancel`)")]
    stopped_to: Option<go_on::StoppedTo>,
    /// The next `start_turn` carries on in this turn, which stopped for this (`go_on`).
    #[handoff(derived = "set and read as one turn goes on, before a hand-over can come")]
    goes_on: Option<(i64, crate::agent::fallback::carry::Cut)>,
    /// A cancelled turn still running past this stops its agent process.
    #[handoff(live = "a stop the agent hasn't answered ties it to the host (`Tie::Cancel`)")]
    cancel_deadline: Option<Instant>,
    /// When the agent last sent an update, or the turn began.
    #[handoff(derived = "the take-over, as the turn's quiet time starts again")]
    heard: Instant,
    /// How long the running turn's agent has said nothing, and the card that says so (`silence`).
    #[handoff(derived = "the take-over, as the turn's quiet time starts again; its card expires with the host")]
    silence: silence::Silence,
    /// Last stderr lines of an agent process that just exited.
    #[handoff(derived = "read as an agent exits, which ends what a host could hand over")]
    exit_tail: Option<String>,
    /// The error the agent said its turn ended in while answering it as a success (pi, `codync_agent::pi::turn_result`).
    #[handoff(derived = "set and read as a prompt is answered, which ends the turn before a hand-over")]
    agent_error: Option<String>,
    /// Why pi runs without Codync's tools, as the chat was last told (`tools_missing`).
    #[handoff(derived = "told again at most once after a take-over")]
    tools_missing: Option<codync_agent::pi::ToolsMissing>,
    /// The opening of the text the agent streamed this turn (`updates::AGENT_TEXT_KEPT`), so a refusal that opens
    /// with a limit notice can be told from a real one.
    #[handoff(durable)]
    agent_text: String,
    /// An Antigravity `"\n⚠ <limit>\n"` chunk held until the turn ends: flushed as ordinary text if more content
    /// arrives, or turned into a limit [`RpcError`](codync_agent::acp::RpcError) when `end_turn` follows immediately.
    #[handoff(durable)]
    pending_limit_notice: Option<acp::refusal::LimitNotice>,
    /// The latest content chunk was an unrecognized Antigravity `"\n⚠ <quota/limit>\n"` notice; cleared by any
    /// subsequent content event and copied into `end_turn_mentions_limit` if the turn still ends `end_turn`.
    #[handoff(durable)]
    last_chunk_unrecognized_limit: bool,
    /// The turn ended in a refusal that stayed one though its text names a limit (`turn_finished`).
    #[handoff(derived = "set and read as a turn ends")]
    refusal_mentions_limit: bool,
    /// An Antigravity turn ended `end_turn` after a final `"\n⚠ …\n"` chunk naming a limit that wasn't recognized.
    #[handoff(derived = "set and read as a turn ends")]
    end_turn_mentions_limit: bool,
    /// The agent's process is stale (its tools changed, or the grants, keys or sign-in it started with are gone): a new
    /// one starts before the next turn, which reopens its session. An agent that can't reopen one keeps its process.
    #[handoff(live = "a restart it is due for ties it to the host (`Tie::Restart`)")]
    restart_before_turn: bool,
    /// As `restart_before_turn`, unless the agent runs work in the background then, which a restart would end; the
    /// turn after checks again.
    #[handoff(derived = "set as the agent is taken over")]
    restart_when_free: Option<FreeRestart>,
    /// A change that restarts the agent (`restart_agent`) came during a turn: it restarts once the turn ends.
    #[handoff(live = "a restart it is due for ties it to the host (`Tie::Restart`)")]
    restart_after_turn: bool,
    /// What the agent says about Fast mode; clients see it in the bot's runtime.
    #[handoff(derived = "its kv row (`fast_mode::stored_key`)")]
    fast_support: FastModeSupport,
    /// When idle sessions and agents were last looked for.
    #[handoff(derived = "this process's clock")]
    idle_checked: Instant,
    /// Work its agent reported running in the background ended, a thread's with nothing else left: until when the agent
    /// is given to begin a turn by itself about it (`background_tasks::own_turn_wait`), before a thread is asked for its
    /// report and a chat is free for its rebase.
    #[handoff(derived = "not handed over: the thread is asked for its report through its task (`work::pick_up`)")]
    own_turn_due: Option<Instant>,
    /// The agent's own turn ended, and it may begin the next at once (`background_tasks::OWN_TURN_REST`).
    #[handoff(live = "while set, a turn the agent began by itself ties it to the host (`Tie::AgentTurn`)")]
    own_turn_rest: Option<background_tasks::Rest>,
    /// How far the running turn is over, for a turn the agent begins behind it (`background_tasks::own_turn_comes`).
    #[handoff(derived = "read and cleared as a turn ends, whose agent isn't handed over then")]
    ending: Ending,
    /// The turns the agent began by itself in the running one while a message of the user's waited.
    #[handoff(derived = "not handed over: counted again from the take-over")]
    passed_message: u32,
    /// What tells of the turns of an agent that begins them by itself without a word (`untold_turns`).
    #[handoff(derived = "not handed over: its goal tools say it again")]
    untold: untold_turns::Untold,
    /// The user's last Stop, which holds until they, or a task, write to the bot again (`after_stop`).
    #[handoff(derived = "not handed over: the round it is held for begins moments after it")]
    held_stop: Option<after_stop::HeldStop>,
    /// The agent began a turn by itself on a held side session, or on one still in the mode before the user's last
    /// pick: its live session switches before anything else is handled (`background_tasks::hold_own_turn`).
    #[handoff(derived = "set and read while one update is handled, before a hand-over can come")]
    own_turn_unsynced: bool,
    /// When what a thread left running detached was last looked for (`background_work::tend_detached`).
    #[handoff(derived = "this process's clock")]
    detached_checked: Instant,
    /// The actor row as this host last wrote it (`adopt::keep_row`), so only a change is written.
    #[handoff(derived = "this process's last write")]
    row: Option<String>,
    /// The running turn's place in the fallback chain (see `fallback`).
    #[handoff(derived = "not handed over: a taken-over turn starts at the top of its chain")]
    relay: fallback::Relay,
    /// The running turn's `session/prompt`, which a later host can wait on in its place (`adopt`).
    #[handoff(durable)]
    prompt_id: Option<i64>,
    /// When this host sent that prompt (`None` for one it took over).
    #[handoff(derived = "none for a taken-over prompt")]
    prompt_sent: Option<SystemTime>,
    /// Whether the running turn's chosen process carried Antigravity's Turbo launch flag, kept even if that process
    /// exits or is force-stopped before `report_turn`.
    #[handoff(derived = "from the taken-over agent's command")]
    turn_turbo: bool,
    /// A rewind waiting for the running turn to end (`rewind`).
    #[handoff(live = "a rewind stops the turn, which ties the agent to the host (`Tie::Cancel`)")]
    rewinding: Option<rewind::Pending>,
    /// The running turn's start was cut short by a command that still waits in the inbox (`opening`).
    #[handoff(live = "a turn that starts ties the agent to the host (`Tie::Opening`)")]
    start_cut: bool,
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
        while self.ending != Ending::NextWaits
            && let Some(inc) = self.conn.as_mut().and_then(|c| c.rx.try_recv().ok())
        {
            match inc {
                // No agent ends a turn it waits on: a request queued here is for work after it, unless it began a turn
                // of its own meanwhile, which this one goes on with.
                Incoming::Request(request) if self.agent_turn.is_none() => self.answer_outside_turn(request).await,
                inc => self.on_incoming(Some(inc)).await,
            }
        }
        // What waited for this end is read again.
        let next_waits = std::mem::replace(&mut self.ending, Ending::No) == Ending::NextWaits;
        self.goal_after(&done);
        // One of those began a turn of the agent's own: this one, its prompt answered, goes on with it (`turn_ended`).
        if self.agent_turn.is_some() {
            self.prompt_id = None;
            self.held_done = Some(done);
            self.keep_row().await;
            return;
        }
        // Checkpoint updates drained above before async turn-end checks; the prompt answer stays held until finish_turn.
        self.keep_row().await;
        // A refusal that streamed a limit notice (or an Antigravity `end_turn` right after its `"\n⚠ <limit>\n"` chunk)
        // is the fallback chain's limit error, not a decline or a completed reply.
        let text = std::mem::take(&mut self.agent_text);
        let pending = self.pending_limit_notice.take();
        let unrecognized_end_turn = std::mem::take(&mut self.last_chunk_unrecognized_limit);
        let done = done.and_then(|result| match pending {
            Some(notice) => acp::refusal::end_turn_limit_result(result, notice).map(|(result, raw)| {
                self.record_text(&raw);
                result
            }),
            None => acp::refusal::prompt_result(result, &text),
        });
        self.refusal_mentions_limit =
            done.as_ref().is_ok_and(|r| r["stopReason"] == "refusal") && acp::refusal::mentions_limit(&text);
        self.end_turn_mentions_limit =
            done.as_ref().is_ok_and(|r| r["stopReason"] == "end_turn") && unrecognized_end_turn;
        let done = background_tasks::joined_end(done, self.joined_failure.take());
        let done = codync_agent::pi::turn_result(done, self.agent_error.take());
        let done =
            crate::agent::auth::prompt_result(&self.hub, &self.cfg, &self.cfg.cwd, done, self.session_model()).await;
        let Some(done) = self.ends_as(done, &text, done_tx).await else { return };
        if let Err(error) = &done
            && (self.fall_back(error, done_tx).await || self.retry_refused_as_busy(error, done_tx).await)
        {
            return;
        }
        let done = self.explain_thrashing(done);
        let session = self.turn_session.clone();
        let failed = done.as_ref().is_err_and(acp::may_end_session);
        let left = self.left_running(&done).await;
        let kept = self.finish_turn(&done, left.as_ref());
        if let Some((rebase, ok)) = self.rebase_ended.take() {
            self.finish_rebase(rebase, ok).await;
        }
        if kept {
            // Its task waits on what it left running, in this session and this agent: nothing of either goes.
            self.keep_row().await;
            return self.next_in_queue(done_tx).await;
        }
        match session {
            // A thread's session is spent with its turn; a task that follows reopens it. A group chat keeps its
            // agent for the room's next turn, as a bot does for its chat.
            Some(sid) if self.cfg.in_box() => self.release_spent(&sid).await,
            Some(sid) if failed => self.close_reopenable(&sid).await,
            _ => {}
        }
        // An agent already in its next turn stops after that one.
        if !next_waits {
            self.retire_locked().await;
        }
        self.stop_spent().await;
        self.keep_row().await;
        if self.queue.is_empty() {
            self.check_rebase(crate::analytics::RebaseCause::TurnEnd).await;
        }
        self.next_in_queue(done_tx).await;
    }

    /// `interrupted`: the previous host process stopped a turn in the bot's chat; resume it first. `kept`: it left
    /// that turn running in the agent's shim, to take over instead.
    async fn run(&mut self, interrupted: Option<Lane>, kept: Option<Kept>) {
        let (done_tx, mut done_rx) = mpsc::unbounded_channel::<Done>();
        self.done_tx = Some(done_tx.clone());
        let mut flush_tick = tokio::time::interval(Duration::from_millis(300));
        // A side session is held from the start, between its turns too (what its agent asks outside a turn).
        self.hold_turn();
        self.reopen_card();
        if let Some(record) = kept.as_ref().filter(|k| k.side.is_some()) {
            self.take_side(record, &done_tx).await;
        } else if let Some(lane) = interrupted {
            self.take_over(lane, kept, &done_tx).await;
        } else if let Some(kept) = kept.as_ref().filter(|kept| kept.turn.is_none()) {
            self.take_idle(kept).await;
        } else if let Some(kept) = &kept {
            self.drop_kept(kept, Unkept::NotResumed).await;
        }
        loop {
            self.end_cut_start(&done_tx).await;
            tokio::select! {
                cmd = self.inbox.recv() => {
                    let Some(cmd) = cmd else { break };
                    let shape = self.row_shape();
                    if !self.on_cmd(cmd, &done_tx).await { break }
                    if self.row_shape() != shape {
                        self.keep_row().await;
                    }
                }
                Some(file) = self.files.rx.recv() => {
                    let shape = self.row_shape();
                    self.finish_file(file);
                    if self.row_shape() != shape {
                        self.keep_row().await;
                    }
                }
                inc = recv_incoming(&mut self.conn), if self.ending != Ending::NextWaits => {
                    let shape = self.row_shape();
                    self.on_incoming(inc).await;
                    if self.row_shape() != shape {
                        self.keep_row().await;
                    }
                }
                Some(done) = done_rx.recv() => self.turn_ended(done, &done_tx).await,
                done = in_place::answer(&mut self.in_place) => self.in_place_answered(done, &done_tx).await,
                _ = flush_tick.tick() => {
                    self.flush(false);
                    // The actor row as things stand; then the agent's shim holds only what this host hasn't handled.
                    self.keep_row().await;
                    self.expire_abandoned_decisions();
                    self.expire_unbound_kept(false);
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
                    self.tend_in_place();
                    self.tend_own_turn().await;
                    self.tend_detached().await;
                    self.tend_wake(&done_tx).await;
                    self.tend_silence();
                    self.release_idle().await;
                    // The idle check may have queued a rebase; a compaction in place that ended without its answer
                    // leaves what waited for it.
                    if self.turn.is_none() && (!self.queue.is_empty() || self.rewinding.is_some()) {
                        self.next_in_queue(&done_tx).await;
                    }
                },
            }
        }
        self.shut_down().await;
    }

    /// The actor's end: its agent stays in its shim for the next host, or stops here with what waits on it.
    async fn shut_down(&mut self) {
        // The next host isn't told again what its steps printed so far.
        self.keep_cut_texts();
        // First: what is let go below (its cards' requests) mustn't reach an agent that stays.
        let kept = self.leave_running().await;
        if !kept {
            self.forget_row();
        }
        self.files.cancel();
        // What its turn held goes with it. Not once the thread runs again already: the user wrote to its thread as this
        // actor was on its way out, and the turn there by now is the next actor's.
        if self.turn.is_some() || !self.hub.has_actor(&self.cfg.id) {
            self.hub.end_turn(&self.cfg.id);
        }
        self.complete_group(Err(anyhow!("bot shut down")), false);
        // Its cards may sit in another chat (a group's, a thread's parent's), which outlives it. A kept agent's stay
        // open: its requests come back to them on the next host, and its calls wait on theirs across the restart.
        if kept {
            self.perms.clear();
        } else {
            self.expire_perms();
            self.expire_network_cards();
            self.expire_unbound_kept(true);
            self.expire_action_cards(self.hub.is_stopping());
        }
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
        if self.cfg.is_group_chat() { self.side() } else { &self.cfg.id }
    }

    /// Who this actor is to its group or chat: in a group, the member its chat is there (the bot, or for a thread's
    /// side session in a conversation the thread); anywhere else, the bot it is to the user.
    fn side(&self) -> &str {
        crate::store::group_chat_member(&self.cfg.id).unwrap_or_else(|| self.cfg.owner())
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

    /// Adds an entry to the current lane, signed by this bot (a group shows who said it; a group chat signs as
    /// its bot).
    fn add(&self, kind: EntryKind, turn: i64, mut data: Value) -> Option<Entry> {
        self.sign(kind, &mut data);
        self.hub.add_entry(&self.lane, kind, turn, &data)
    }

    /// [`Self::add`] for what the agent's line being handled makes (one entry of each kind at most). A host killed
    /// before the actor row recorded the line has the next one read it again: it finds the entry instead of adding a
    /// second.
    fn add_said(&self, kind: EntryKind, turn: i64, mut data: Value) -> Option<Entry> {
        let Some(line) = self.conn.as_ref().and_then(|conn| conn.acp.line(&conn.rx)) else {
            return self.add(kind, turn, data);
        };
        self.sign(kind, &mut data);
        match self.hub.add_entry_once(&format!("{line}-{}", kind.as_str()), &self.lane, kind, turn, &data) {
            Ok((entry, _)) => Some(entry),
            Err(error) => {
                tracing::error!(bot = %self.cfg.id, error = format!("{error:#}"), kind = kind.as_str(), "couldn't save what the agent said");
                None
            }
        }
    }

    /// Signs an entry of this bot's in the current lane.
    fn sign(&self, kind: EntryKind, data: &mut Value) {
        data["author"] = self.author().into();
        if self.cfg.is_thread_side() && matches!(kind, EntryKind::Agent | EntryKind::Permission) {
            crate::chat::work::names::sign(&self.hub, self.side(), data);
        }
        if let (EntryKind::Agent, Some(call)) = (kind, &self.turn_call) {
            data["call"] = call.clone().into();
        }
        if kind != EntryKind::Agent || !self.cfg.is_group_chat() {
            return;
        }
        // The rules hold each turn there by themselves, as they are then: it carries what was said there.
        let Some(page) = self.shared_page() else { return };
        let held = crate::chat::rounds::Heard::on(&self.hub, &page.id, self.side()).level();
        if held.is_ceiling() {
            crate::chat::work::level::stamp(data, held);
        }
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
// interface-text-ok: the agent reads it
pub(crate) const RESUME_PROMPT: &str = "Codync restarted on this computer and interrupted you mid-turn. You've been resumed with your full conversation intact. Continue exactly where you left off and finish what you were doing. If your previous step already completed an action, do NOT repeat it — just carry on from there.";

/// How long a cancelled turn may take to wind down before its agent process is stopped.
const CANCEL_GRACE: Duration = Duration::from_secs(15);

async fn recv_incoming(conn: &mut Option<Conn>) -> Option<Incoming> {
    match conn {
        Some(c) => c.rx.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(all(test, unix))]
pub(crate) mod test_support {
    use super::inbox::Inbox;
    use super::{Actor, Cmd, Conn, Lane, Seg};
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
        /// Where the actor's commands come from.
        pub(in crate::agent::bot) commands: mpsc::UnboundedSender<Cmd>,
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
    params = msg.get("params", {{}})
    note(method, params)
    if rid is None:
        continue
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
        let (commands, rx) = mpsc::unbounded_channel();
        let actor = Actor {
            hub: hub.clone(),
            inbox: Arc::new(Inbox::new(rx)),
            base: cfg.clone(),
            cfg,
            conn,
            session_id: session.clone(),
            run_sessions: std::collections::HashMap::new(),
            lane,
            turn_session: session,
            active_group: None,
            round: None,
            round_over: None,
            active_workflow: None,
            routine_deadline: None,
            routine_timed_out: false,
            session_fresh: false,
            model_moved: false,
            fork_failed: false,
            unfiled: super::codex_section::Unfiled::default(),
            compacted_away: std::collections::HashSet::new(),
            compacting: None,
            in_place: None,
            rebase_ended: None,
            settings_waiting: false,
            ticked_at: 0,
            raw_prompt: false,
            handoff: None,
            compaction_notice: None,
            not_compacted: None,
            dreamer: mpsc::unbounded_channel().0,
            turn_text: None,
            versions: crate::agent::versions::Saves::default(),
            turn_entries: Vec::new(),
            turn_all_entries: Vec::new(),
            turn_call: None,
            turn_memory_revision: String::new(),
            turn_told: Vec::new(),
            turn_patches: Vec::new(),
            told: None,
            turn_reminders: 0,
            turn_context_bytes: 0,
            announce: None,
            first_prompt: None,
            turn: None,
            queue: std::collections::VecDeque::new(),
            steers_in_flight: std::collections::HashMap::new(),
            held_done: None,
            task_source: crate::chat::work::Source::Bot,
            turn_carried: None,
            own_row: false,
            turn_hops: 0,
            host_turn: None,
            records: Vec::new(),
            prompt_call: None,
            seg: Seg::None,
            tools: std::collections::HashMap::new(),
            step_texts: std::collections::HashMap::new(),
            scripts: super::Scripts::default(),
            allowed: std::collections::HashMap::new(),
            first_call: None,
            subagents: std::collections::HashMap::new(),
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
            action_cards: std::collections::HashSet::new(),
            loose_cards: std::collections::HashSet::new(),
            network: Arc::default(),
            network_cards: std::collections::HashMap::new(),
            kept_cards: super::kept_cards::KeptCards::default(),
            asked: std::collections::HashMap::new(),
            open_card: None,
            asked_in_vain: false,
            stop_requested: false,
            stopped_for_message: false,
            stopped_to: None,
            goes_on: None,
            cancel_deadline: None,
            heard: std::time::Instant::now(),
            silence: super::silence::Silence::new(),
            exit_tail: None,
            agent_error: None,
            tools_missing: None,
            agent_text: String::new(),
            pending_limit_notice: None,
            last_chunk_unrecognized_limit: false,
            refusal_mentions_limit: false,
            end_turn_mentions_limit: false,
            restart_before_turn: false,
            restart_when_free: None,
            restart_after_turn: false,
            fast_support: codync_agent::config::FastModeSupport::default(),
            idle_checked: std::time::Instant::now(),
            own_turn_due: None,
            own_turn_rest: None,
            ending: super::Ending::No,
            passed_message: 0,
            untold: super::untold_turns::Untold::default(),
            held_stop: None,
            own_turn_unsynced: false,
            detached_checked: std::time::Instant::now(),
            row: None,
            relay: super::fallback::Relay::default(),
            prompt_id: None,
            prompt_sent: None,
            turn_turbo: false,
            rewinding: None,
            start_cut: false,
        };
        TurboFixture { actor, commands, log, search_path: Some(search_path), _running: running }
    }
}
