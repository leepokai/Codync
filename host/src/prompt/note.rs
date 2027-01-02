//! `<codync_note>`: Codync's own word to the agent, one kind at a time.

use super::{Element, Tag};

/// What a `<codync_note>` is about, its `kind` attribute (tests and the fake agents tell notes apart by it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// The host restarted and cut the agent's turn off.
    Restart,
    /// The user stopped the agent's turn to have it go on in another permission mode.
    NewMode,
    /// The user had the agent started again, as it had said nothing for long.
    StartedAgain,
    /// What other bots asked this one in their conversations, which its own chat didn't see.
    Conversations,
    /// A conversation's session began as a copy of the bot's own chat.
    ForkedChat,
    /// A group chat's session began new, with nothing of the bot's own chat to tell it.
    NewChat,
    /// The line said with each message in the bot's own chat (`work::EACH_TURN`).
    EachTurn,
    /// What the bot's event box holds now.
    EventBox,
    /// The user picked a skill for this message.
    Skill,
    /// The message is about one of the bot's artifacts.
    Artifact,
    /// The user started a voice call and the bot speaks first.
    VoiceCall,
    /// A login the user saved for the bot (`request_login`).
    Login,
    /// A connector the user finished setting up (`request_connection`, `request_secret`).
    Connection,
    /// How a thread works and ends its task: its last message is the report.
    TaskRules,
    /// The work was begun in another thread and set aside.
    CutIn,
    /// The host asks a thread for its report: nothing of its task runs any more.
    ReportDue,
    /// A thread's new session is told the work its last one did.
    PickedUp,
    /// The user wrote to a thread directly.
    InThread,
    /// Where a thread's changes are: the git worktree it works in.
    Worktree,
    /// Where a thread works on another computer: its folder there, or the worktree made there for it.
    RemoteFolder,
    /// The end of a turn of task reports.
    TaskReports,
    /// The end of a turn of `send_message` replies.
    BotReplies,
    /// A notice from Codync Network in the user's own agent session.
    Network,
    /// A thread's changes would conflict with another thread's (`work::overlap`).
    Overlap,
}

impl NoteKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::NewMode => "new_mode",
            Self::StartedAgain => "started_again",
            Self::Conversations => "conversations",
            Self::ForkedChat => "forked_chat",
            Self::NewChat => "new_chat",
            Self::EachTurn => "each_turn",
            Self::EventBox => "event_box",
            Self::Skill => "skill",
            Self::Artifact => "artifact",
            Self::VoiceCall => "voice_call",
            Self::Login => "login",
            Self::Connection => "connection",
            Self::TaskRules => "task_rules",
            Self::CutIn => "cut_in",
            Self::ReportDue => "report_due",
            Self::PickedUp => "picked_up",
            Self::InThread => "in_thread",
            Self::Worktree => "worktree",
            Self::RemoteFolder => "remote_folder",
            Self::TaskReports => "task_reports",
            Self::BotReplies => "bot_replies",
            Self::Network => "network",
            Self::Overlap => "overlap",
        }
    }

    /// A note's opening, `<codync_note kind="…">`, for tests that look for it in a prompt.
    #[cfg(test)]
    pub fn open(self) -> String {
        format!("<{} kind=\"{}\">", Tag::CodyncNote.name(), self.name())
    }

    /// An empty note of this kind, for one whose lines hold outside words too (`Element::data`).
    pub fn element(self) -> Element {
        Element::new(Tag::CodyncNote).attr("kind", self.name())
    }
}

/// `text`, Codync's own words, as a `<codync_note kind="…">`.
pub fn note(kind: NoteKind, text: &str) -> String {
    kind.element().ours(text).to_string()
}
