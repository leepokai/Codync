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

/// Why a bot's connectors' tools are asked for again (`Cmd::RefreshTools`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// A connector it has was edited (its keys, its settings): its old proxy refuses, so the agent starts again for
    /// its next turn; its tools stay the same, so the cache does too.
    Edited,
    /// A connection the bot asked for (`request_connection`) was set up: its tools come now, on every agent.
    Asked,
    /// A connector that was paused works again: as one turned on (`tools_change`).
    Back,
}

pub enum Cmd {
    /// The user said Not now on the card asking whether the bot's agent (as the chat names it: `name`) may trust its
    /// folder (`market::folder_trust`): it stops, saying why.
    FolderNotTrusted {
        name: String,
    },
    /// A connector the bot has on was edited, set up or came back: its agent starts again for its next turn
    /// (`restart_stale`), or, for one back on an agent that loads its tools upfront while its cache is warm, hears so
    /// in a warm patch (`tools_change`).
    RefreshTools(Refresh),
    /// Scoped agent access was turned on or off: the agent's MCP servers and tokens are those of the other mode, so
    /// an idle agent stops now and a busy one when its turn ends (`scope_changed`).
    ScopeChanged,
    /// A cloud computer's keeper started again, forgetting the grants the agent was started with.
    KeeperRestarted,
    /// A follow-up the bot set for itself is due (`routines::follow_up`): a turn in its own chat.
    FollowUp(String),
    /// One assistant step of a workflow. `step_id` is `workflow_steps.id`.
    WorkflowStep {
        step_id: String,
    },
    /// Stop that step if it is the current turn, or drop it if it is still queued.
    WorkflowStop {
        step_id: String,
    },
    /// One of the bot's tasks looks stuck (`chat::work::watch`): a turn in its chat to look at it.
    Watchdog(crate::chat::work::Stuck),
    /// The user wrote in the bot's chat.
    Send {
        lane: Lane,
        entry_id: String,
        text: String,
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
    /// Conclusions of its conversations wait for the bot's chat (`team::conclusion`): a turn of their own, never held.
    Conclusions,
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
        reply: super::Handover<()>,
    },
    /// `react` from the bot's `chat` MCP server: an emoji on the message the turn answers.
    React {
        emoji: String,
        /// In a room: whose message (see `chat::reactions::in_room`).
        to: Option<String>,
        reply: super::Handover<()>,
    },
    SendFile {
        path: String,
        name: Option<String>,
        /// A voice note's message: the file plays at the top of this text's bubble.
        text: Option<String>,
        /// The message it quotes (`reply_to`).
        quote: Option<Value>,
        cancelled: Arc<std::sync::atomic::AtomicBool>,
        reply: super::Handover<()>,
    },
    /// An artifact the bot just published (`chat::artifacts`): its card (the entry's `data`) in the turn's chat. Answers
    /// the card's entry id.
    PostArtifact {
        data: Value,
        reply: super::Handover<String>,
    },
    /// Its turn in a group's room turn.
    Group(Box<GroupTurn>),
    /// The group's room turns stopped: drop its queued turns, stop a running one.
    CancelGroup {
        chat: String,
    },
    /// Stop everything the bot does and has waiting ([`Hub::stop_bot`]). `seen`: the newest entry of its chat as Stop
    /// was pressed, so a message saved by then and still on its way here stops too, and one sent after it doesn't.
    Stop {
        seen: i64,
    },
    /// The thread's turn hung instead of reporting, its transcript last changed at `step` (`work::watch`): the turn
    /// stops unless something came since. What waits behind it stays.
    StopHung {
        step: i64,
    },
    /// A thread's task ended or was set aside (`work::task_over`): its open choice card in its bot's chat goes
    /// unanswered.
    TaskOver,
    /// A rewind of its bot's chat took back the thread's choice cards there (`ids`): they no longer wait on the user
    /// (#847).
    CardsTakenBack {
        ids: Vec<String>,
    },
    /// A `request_decision` call (`chat::decision`): its card in the turn's chat, open until the user answers;
    /// `reply` gets the card's id once it is up.
    Ask {
        data: Value,
        started_at: i64,
        reply: super::Handover<String>,
    },
    /// The user pressed one of a card's options (`respondDecision`), or an outside app picked one (`by`).
    Decision {
        entry_id: String,
        choice: String,
        by: Option<crate::chat::work::external::StartedBy>,
        reply: super::Handover<Value>,
    },
    Permission {
        entry_id: String,
        option_id: Option<String>,
    },
    /// One of Codync's own actions asks the user before it runs (`crate::actions`): its approval card, on the agent's
    /// kind of card, names the action's row. The reply is the card's id.
    ShowAction {
        /// The action's kind (`actions::Kind`), on its card as `actionKind`.
        kind: &'static str,
        title: String,
        detail: String,
        action: String,
        reply: super::Handover<String>,
    },
    /// Its sandboxed agent wants to reach a domain the bot's list doesn't have (`sandbox::Proxy`, which waits on
    /// `Actor::network` for the answer).
    ReachHost {
        host: String,
    },
    /// An action's card this actor posted no longer waits (pressed or expired), for its status line.
    CardSettled {
        entry_id: String,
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
    Reconfigure(Box<BotConfig>),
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

pub(super) enum Queued {
    FollowUp(String),
    WorkflowStep(String),
    Watchdog(crate::chat::work::Stuck),
    User {
        lane: Lane,
        entry_id: String,
        text: String,
    },
    BotReply(crate::chat::team::BotReply),
    Conclusions,
    Prompt {
        text: String,
        call: Option<String>,
    },
    /// A rebase the host decided on (`rebase`): the threshold's at a turn's end, or the condition's.
    Rebase(super::rebase::Rebase),
    Group(Box<GroupTurn>),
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
    /// The watchdog's look at a task that seems stuck (`Cmd::Watchdog`): the bot acts on it, which alerts like a
    /// reply, or passes. A restart doesn't resume it: the next look asks again if the task still seems stuck.
    Watchdog,
    /// The conclusions of the bot's conversations (`Cmd::Conclusions`): the bot carries on with them, which alerts like a
    /// reply. A restart doesn't resume it: they wait in the store until it read them. `work`: one carries a report of
    /// the bot's own work, which alerts as a report the user waits for.
    Conclusions { work: bool },
    /// One the agent began by itself in the bot's chat (`background_tasks`): about work it left in the background, or
    /// a message from another of the user's sessions. Alerts like a reply, unless it had nothing to say. No prompt to
    /// resume it with.
    Own,
}

impl HostTurn {
    /// Whether a host restart in the middle of it resumes it.
    pub(super) fn resumed(self) -> bool {
        match self {
            Self::Opening | Self::Watchdog | Self::Conclusions { .. } | Self::Own => false,
            Self::FollowUp => true,
        }
    }

    /// Whether its end alerts the user, as a reply's does.
    pub(super) fn alerts(self) -> bool {
        match self {
            Self::Opening => false,
            Self::FollowUp | Self::Watchdog | Self::Conclusions { .. } | Self::Own => true,
        }
    }

    /// What `turn_finished` reports as its source.
    pub(super) fn source(self) -> TurnSource {
        match self {
            Self::Opening | Self::Conclusions { .. } => TurnSource::Host,
            Self::FollowUp => TurnSource::FollowUp,
            Self::Watchdog => TurnSource::Watchdog,
            Self::Own => TurnSource::Agent,
        }
    }
}
