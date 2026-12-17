//! What reaches a bot's actor ([`Cmd`]) and the turns that wait in its queue ([`Queued`]).

use crate::analytics::TurnSource;
use crate::chat::group::GroupTurn;
use crate::store::{BotConfig, Lane};
use anyhow::Result;
use serde_json::Value;
use std::sync::Arc;

/// Who started a bot's new session (`Cmd::NewSession`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartedBy {
    /// The user, from the bot's menu or `/new`: the chat gets its *New session* divider.
    User,
    /// A group member's group chat that took its most turns (`chat::group::chats`): nobody reads that chat.
    Rollover,
}

pub enum Cmd {
    /// A connector the bot has on was edited or set up: its agent starts again for its next turn (`restart_stale`).
    RefreshTools,
    /// A cloud computer's keeper started again, forgetting the grants the agent was started with.
    KeeperRestarted,
    /// A follow-up the bot set for itself is due (`routines::follow_up`): a turn in its own chat.
    FollowUp(String),
    /// One of the bot's tasks ended (`chat::work`): its report, for a turn in the bot's chat.
    TaskReport(crate::chat::work::Report),
    /// One assistant step of a workflow. `step_id` is `workflow_steps.id`.
    WorkflowStep {
        step_id: String,
        /// The pause generation when the step was handed to the actor.
        sent_epoch: u64,
        /// Admission was closed when the step was handed on. A resume does not move the epoch.
        sent_blocked: bool,
    },
    /// Stop that step if it is the current turn, or drop it if it is still queued.
    WorkflowStop {
        step_id: String,
    },
    /// One of the bot's tasks looks stuck (`chat::work::watch`): a turn in its chat to look at it.
    Watchdog(crate::chat::work::Stuck),
    /// A thread answered the bot's question (`tell_thread`'s `reply`), or asks the bot something (`ask_chat`): a turn
    /// in its chat with it.
    TaskAnswer {
        prompt: String,
        /// The task's hops: a task added in that turn carries them on.
        hops: u8,
        /// Carried ceiling for the chat turn (`Allow` for this computer's own threads).
        access: codync_network::Access,
        /// The thread's question, which follows this turn (`work::ask_chat`).
        question: Option<crate::chat::work::ask_chat::Question>,
    },
    /// The thread this one waited for ended without answering (`chat::work::peer`): the message that says so.
    PeerGone {
        thread: String,
        data: Value,
    },
    /// The user wrote in the bot's chat.
    ///
    /// `arrived_epoch` and `arrived_blocked` are one [`crate::hub::pause::Generation`] from the moment
    /// the message was handed on. The actor must not decide from the flag it sees when it reads this.
    Send {
        lane: Lane,
        entry_id: String,
        text: String,
        arrived_epoch: u64,
        arrived_blocked: bool,
    },
    /// The user wants a queued message of theirs handled now (`steer`).
    Steer {
        entry_id: String,
    },
    /// What the agent made of a steered message (`_session/steering`).
    Steered {
        entry_id: String,
        outcome: Result<codync_agent::acp::Steered>,
    },
    /// The user took back a queued message of theirs (`unqueue`).
    Unqueue {
        entry_id: String,
    },
    /// The user's Edit on a queued message of theirs (`recallQueued`): back to their message box, unless too late.
    Recall {
        entry_id: String,
        ask: super::RecallAsk,
        reply: tokio::sync::oneshot::Sender<std::result::Result<super::Recalled, super::RecallRefused>>,
    },
    /// How a request this bot sent came out: a turn of its own, with any others that arrive meanwhile.
    BotReply(crate::chat::team::BotReply),
    /// A turn the host starts in the bot's own chat, with no message of the user's (the lead opening a call): its
    /// reply is that call's (`chat::calls`).
    Prompt {
        text: String,
        call: Option<String>,
    },
    /// `send_message` from the bot's `chat` MCP server: a message for the user, now.
    SendToUser {
        text: String,
        /// The message it quotes (`reply_to`), as `chat::replies::quote` stores it.
        quote: Option<Value>,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    /// `react` from the bot's `chat` MCP server: an emoji on the message the turn answers.
    React {
        emoji: String,
        /// In a room: whose message (see `chat::reactions::in_room`).
        to: Option<String>,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    SendFile {
        path: String,
        name: Option<String>,
        /// A voice note's message: the file plays at the top of this text's bubble.
        text: Option<String>,
        /// The message it quotes (`reply_to`).
        quote: Option<Value>,
        cancelled: Arc<std::sync::atomic::AtomicBool>,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    /// An artifact the bot just published (`chat::artifacts`): its card (the entry's `data`) in the turn's chat. Answers
    /// the card's entry id.
    PostArtifact {
        data: Value,
        reply: tokio::sync::oneshot::Sender<Result<String>>,
    },
    /// Its turn in a group's room turn.
    Group(GroupTurn),
    /// The group's room turns stopped: drop its queued turns, stop a running one.
    CancelGroup {
        chat: String,
    },
    Stop,
    /// A thread's task ended or was set aside (`work::task_over`): its open choice card in its bot's chat goes
    /// unanswered.
    TaskOver,
    /// A `request_decision` call (`chat::decision`): its card in the turn's chat, open until the user answers;
    /// `reply` gets the card's id once it is up.
    Ask {
        data: Value,
        started_at: i64,
        reply: tokio::sync::oneshot::Sender<Result<String>>,
    },
    /// The user pressed one of a card's options (`respondDecision`), or an outside app picked one (`by`).
    Decision {
        entry_id: String,
        choice: String,
        by: Option<crate::chat::work::external::StartedBy>,
        reply: tokio::sync::oneshot::Sender<Result<Value>>,
    },
    /// The bot's chat answers this thread's open `request_decision` card for the user, on their word: `message` is the
    /// user's message its turn answers (`answer_thread`'s `forUser`). Never an approval or the agent's own question.
    AnswerForUser {
        answer: String,
        message: String,
        reply: tokio::sync::oneshot::Sender<Result<Value>>,
    },
    Permission {
        entry_id: String,
        option_id: Option<String>,
    },
    /// A Codync tool asks the user before it acts (`chat::manage`), on the agent's kind of approval card.
    Approve {
        title: String,
        detail: String,
        reply: tokio::sync::oneshot::Sender<bool>,
    },
    /// The bot's main session starts over: who asked decides whether the chat shows it.
    NewSession(StartedBy),
    /// The user rewound the chat to their message `entry_id` (`rewind`), with the bot's folder when `folder`. The
    /// reply carries the message's text for their message box.
    Rewind {
        entry_id: String,
        folder: bool,
        reply: tokio::sync::oneshot::Sender<Result<super::Rewound>>,
    },
    /// ↑ right after a Stop (`recallStopped`): the stopped turn's message comes back to the box (`Actor::recall_stopped`).
    RecallStopped {
        ask: super::RecallAsk,
        reply: tokio::sync::oneshot::Sender<std::result::Result<super::Recalled, super::RecallRefused>>,
    },
    /// Everything about the bot except its pause: a snapshot of the saved row, taken when some save was built
    /// (a lead change, a fallback switch, a thread's setup). Its `paused` is not read: a pause travels only on
    /// [`Cmd::Paused`], sent by the save that changed it, so a snapshot taken before a pause and delivered after
    /// it (or one taken during a pause and delivered after its resume) cannot move the flag.
    Reconfigure(Box<BotConfig>),
    /// The bot's pause changed: it stops the running turn, cancels its routines and closes what waits on it; a
    /// resume lets what stayed queued go on. `pause_epoch` is the generation the notice was issued under (the one
    /// `Pause::block` stored): a notice older than the running turn's generation does not cancel that turn. The
    /// bot's own actor gets this as well as each of its live threads, whose admission follows its flag.
    Paused {
        paused: bool,
        pause_epoch: u64,
    },
    /// The user wants the bot's own agent again (`switchBack`).
    SwitchBack,
    /// A voice call ended (`chat::calls`): its replies show in the chat again, and dreaming reads it.
    CallEnded {
        call: String,
    },
    /// A room turn of one of the bot's group chats ended (`chat::group::chats`): the user's words there and
    /// its reply, for the bot's dreaming as its own chat's turns are.
    Dream(crate::chat::naming::Turn),
    /// The user wrote in one of the bot's groups: its dreaming counts that, whether or not the bot answers there.
    DreamRecount,
    Shutdown,
}

/// Work waiting on the actor, and the pause generation it was admitted under.
///
/// `start_turn` admits with `epoch` for work whose permission is the moment it was queued. A generation read
/// at start time would compare the epoch with itself. A `BotRequest` keeps `pause_epoch` from when it was made, and
/// its room turn carries it (`Asked::pause_epoch`) into the queue's stamp.
pub(super) struct Admitted {
    pub item: Queued,
    pub epoch: u64,
}

pub(super) enum Queued {
    FollowUp(String),
    TaskReport(crate::chat::work::Report),
    WorkflowStep {
        id: String,
        /// The generation captured when the command was accepted, not when it is queued.
        sent_epoch: u64,
    },
    Watchdog(crate::chat::work::Stuck),
    TaskAnswer {
        prompt: String,
        hops: u8,
        access: codync_network::Access,
        question: Option<crate::chat::work::ask_chat::Question>,
    },
    User {
        lane: Lane,
        entry_id: String,
        text: String,
    },
    BotReply(crate::chat::team::BotReply),
    Prompt {
        text: String,
        call: Option<String>,
    },
    /// A compaction the host decided on (see `compaction`); `idle` while the user is away.
    Compact {
        idle: bool,
    },
    Group(GroupTurn),
}

/// A turn the host starts in the bot's own chat, with no message of the user's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HostTurn {
    /// The lead opening a call (`Cmd::Prompt`): heard on the call, so it alerts no one and isn't resumed after a
    /// restart (the call is over).
    Opening,
    /// A follow-up the bot set for itself (`Cmd::FollowUp`): alerts like a reply, unless it had nothing to say,
    /// and is resumed after a restart as the follow-up it is.
    FollowUp,
    /// The reports of the bot's tasks (`Cmd::TaskReport`): the bot tells the user what they found, which alerts like
    /// a reply. A restart doesn't resume it: the reports it didn't answer come again (`work::restore`).
    TaskReport,
    /// The watchdog's look at a task that seems stuck (`Cmd::Watchdog`): the bot acts on it, which alerts like a
    /// reply, or passes. A restart doesn't resume it: the next look asks again if the task still seems stuck.
    Watchdog,
    /// A thread's answer to the bot's question (`tell_thread`'s `reply`), or a thread's question (`ask_chat`)
    /// (`Cmd::TaskAnswer`): the bot acts on it, which alerts like a reply. A restart doesn't resume it.
    TaskAnswer,
}

impl HostTurn {
    /// Whether a host restart in the middle of it resumes it.
    pub(super) fn resumed(self) -> bool {
        match self {
            Self::Opening | Self::TaskReport | Self::Watchdog | Self::TaskAnswer => false,
            Self::FollowUp => true,
        }
    }

    /// Whether its end alerts the user, as a reply's does.
    pub(super) fn alerts(self) -> bool {
        match self {
            Self::Opening => false,
            Self::FollowUp | Self::TaskReport | Self::Watchdog | Self::TaskAnswer => true,
        }
    }

    /// What `turn_finished` reports as its source.
    pub(super) fn source(self) -> TurnSource {
        match self {
            Self::Opening | Self::TaskReport | Self::TaskAnswer => TurnSource::Host,
            Self::FollowUp => TurnSource::FollowUp,
            Self::Watchdog => TurnSource::Watchdog,
        }
    }
}
