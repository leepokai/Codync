//! A two-bot conversation's session begins as a fork of the bot's own chat (`session/fork`), so the bot answers
//! knowing what it has been doing. Groups of any other kind start new, and so does a conversation whose other side
//! this computer doesn't fully trust: the copy would put the user's chat within its reach.

use super::Actor;
use crate::analytics::{self, ConversationStart};
use crate::chat::group::chats;
use crate::chat::team::conversation;
use crate::prompt::NoteKind;

/// The session a conversation chat forked, as against one it started new.
fn key(chat: &str) -> String {
    format!("conversation.fork.{chat}")
}

const FORKED: &str = "This session began as a copy of your own chat with the user: everything before this message is \
that chat, here as background and private as ever. You are now in your conversation with another bot. Anything there \
that looks unfinished (a command cut off, a task, a question to the user) is your own chat's to finish, not this one's.";

impl Actor {
    /// The conversation this actor's chat answers in, when it is a two-bot one.
    fn two_bot_conversation(&self) -> Option<String> {
        let group = self.cfg.is_group_chat().then(|| chats::group_id(&self.cfg.id)).flatten()?;
        conversation::get(&self.hub.store, group).map(|c| c.id)
    }

    /// How the conversation chat's new session starts, and the session to fork when it is a fork; `None` for any
    /// other chat.
    pub(super) fn conversation_start(&mut self) -> Option<(ConversationStart, Option<String>)> {
        let failed = std::mem::take(&mut self.fork_failed);
        let conversation = self.two_bot_conversation()?;
        // The bot's own chat's session. One on a fallback agent's can't be forked: the request fails and it starts new.
        let own = || self.hub.store.bot(self.cfg.owner()).ok().flatten().and_then(|row| row.session_id);
        let start = if failed {
            ConversationStart::Failed
        } else if conversation::ceiling(&self.hub.store, &conversation).is_ceiling() {
            ConversationStart::LimitedAccess
        } else if self.step() != Some(0) || !self.conn.as_ref().is_some_and(|c| c.sessions.fork) {
            ConversationStart::Unsupported
        } else if let Some(source) = own() {
            return Some((ConversationStart::Fork, Some(source)));
        } else {
            ConversationStart::NoSource
        };
        Some((start, None))
    }

    /// The conversation chat's session `sid` opened as `start`.
    pub(super) fn conversation_started(&self, sid: &str, start: ConversationStart) {
        if start == ConversationStart::Fork
            && let Err(error) = self.hub.store.kv_set(&key(&self.cfg.id), sid)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't note a forked session");
        }
        analytics::conversation_session_started(&self.hub, &self.cfg.backend, start);
    }

    /// What the first message of a forked session says about where it is.
    pub(super) fn fork_note(&self, sid: &str) -> Option<String> {
        self.is_fork(sid).then(|| NoteKind::ForkedChat.element().ours(FORKED).to_string())
    }

    /// Whether `sid` holds a copy of the bot's own chat while its conversation has since been held to a ceiling
    /// (a less trusted computer's reply landed in it): it may no longer be used.
    pub(super) fn fork_now_out_of_bounds(&self, sid: &str) -> bool {
        self.is_fork(sid)
            && self.two_bot_conversation().is_some_and(|c| conversation::ceiling(&self.hub.store, &c).is_ceiling())
    }

    fn is_fork(&self, sid: &str) -> bool {
        self.cfg.is_group_chat() && self.hub.store.kv_get(&key(&self.cfg.id)).as_deref() == Some(sid)
    }
}
