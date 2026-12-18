//! A two-bot conversation's session begins as a fork of the bot's own chat (`session/fork`), so the bot answers
//! knowing what it has been doing. Groups of any other kind start new, and so does a conversation whose other side
//! this computer doesn't fully trust: the copy would put the user's chat within its reach.

use super::Actor;
use crate::analytics::{self, ConversationStart};
use crate::chat::group::chats;
use crate::chat::team::conversation;
use crate::prompt::NoteKind;
use crate::store::BotConfig;

/// Kept while any of a conversation chat's sessions may hold a copy of the bot's own chat, naming the latest fork: so
/// may one parked while a fallback agent answered, or one told the fork's summary.
fn key(chat: &str) -> String {
    format!("conversation.fork.{chat}")
}

const FORKED: &str = "This session began as a copy of your own chat with the user: everything before this message is \
that chat, yours to answer from. You are now in your conversation with another bot. Anything there \
that looks unfinished (a command cut off, a task, a question to the user) is your own chat's to finish, not this one's.";

impl Actor {
    /// The conversation this actor's chat answers in, when it is a two-bot one.
    fn two_bot_conversation(&self) -> Option<BotConfig> {
        let group = self.cfg.is_group_chat().then(|| chats::group_id(&self.cfg.id)).flatten()?;
        conversation::get(&self.hub.store, group)
    }

    /// Whether the user's own chat stays out of `conversation` for the turn starting now: the conversation is limited,
    /// or the turn reads words from elsewhere (an answer to a request this bot sent on from here).
    fn limited(&self, conversation: &BotConfig) -> bool {
        self.hub.ceilings.held(&self.cfg.id).away || conversation::limited(&self.hub.store, conversation)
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
        } else if self.limited(&conversation) {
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
        let forked = self.cfg.is_group_chat() && self.hub.store.kv_get(&key(&self.cfg.id)).as_deref() == Some(sid);
        forked.then(|| NoteKind::ForkedChat.element().ours(FORKED).to_string())
    }

    /// Once a conversation that forked is held to a ceiling (a less trusted computer's reply landed in it), none of
    /// its sessions may be used again: not this one, not a parked one, and no recap of them.
    pub(super) fn leave_fork_past_ceiling(&mut self) {
        let key = key(&self.cfg.id);
        let past = self.cfg.is_group_chat()
            && self.hub.store.kv_get(&key).is_some()
            && self.two_bot_conversation().is_some_and(|c| self.limited(&c));
        if !past {
            return;
        }
        self.drop_parked();
        self.set_session(None, None);
        if let Err(error) = self.hub.store.kv_delete(&key) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't forget a forked session");
        }
    }
}
