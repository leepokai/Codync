//! A conversation's side session begins as a fork of its home session (`session/fork`): the bot's own chat, or for a
//! thread the thread's own session, so it answers knowing what it has been doing, whatever level the other side is at: the user decided the shared prefix (and its prompt
//! cache) is worth that a less-trusted side may hear of the chat (docs/plans/conversations.md#who-talks-from-where).
//! Groups of any other kind start new. The side session runs every turn at the level its conversation reads from the
//! rules ([`Actor::side_hold`]).

use super::Actor;
use crate::analytics::{self, ConversationStart};
use crate::chat::context;
use crate::chat::group::chats;
use crate::chat::team::{Hold, conversation};
use crate::chat::work::{self, Source};
use crate::prompt::NoteKind;
use crate::store::BotConfig;

/// Kept while any of a conversation chat's sessions may hold a copy of the bot's own chat, naming the latest fork: so
/// may one parked while a fallback agent answered, or one told the fork's summary.
fn key(chat: &str) -> String {
    format!("conversation.fork.{chat}")
}

/// Where a fork now is, after the history it copied: its instructions are its source's to the byte
/// (docs/architecture/prompt-format.md#append-only), so this is all it hears of the chat it now is.
const FORKED: &str = "This session began as a copy of your own chat (with the user, or your thread's): \
everything before this message is that chat, yours to answer from. You are now in a conversation with another bot \
or thread. Anything there that looks unfinished (a command cut off, a task, a question to the user) is that chat's \
to finish, not this one's. Your instructions above were your own chat's; from here on, this holds:";

impl Actor {
    /// The conversation this actor's chat answers in, when it is a two-bot one.
    fn two_bot_conversation(&self) -> Option<BotConfig> {
        let group = self.cfg.is_group_chat().then(|| chats::group_id(&self.cfg.id)).flatten()?;
        conversation::get(&self.hub.store, group)
    }

    /// The setup this chat's tools, servers and agent settings are made from, under this chat's own id, and the
    /// source of the work it does: for a group chat its home session's (the bot's own chat, or the thread's), so a
    /// fork lists what the session it copies lists, to the byte (another list reads none of the copied history from
    /// the prompt cache: docs/architecture/prompt-format.md#append-only); any other chat's own.
    pub(super) fn home(&self) -> (BotConfig, Source) {
        if self.cfg.is_group_chat()
            && let Ok(Some(row)) = self.hub.store.bot(self.side())
        {
            let source = work::source_of(&self.hub.store, &row.config);
            return (BotConfig { id: self.cfg.id.clone(), ..row.config }, source);
        }
        (self.cfg.clone(), self.task_source.clone())
    }

    /// What holds every turn of this side session now: the level its conversation reads from the rules
    /// (`conversation::level`); `None` for any other chat, which takes the hold of what it handles.
    pub(super) fn side_hold(&self) -> Option<Hold> {
        let conversation = self.two_bot_conversation()?;
        Some(conversation::hold(&self.hub, &conversation, self.side()))
    }

    /// `conversation_turn`: a turn of this side session began, `by` a message (`message`), the user (`user`) or its agent
    /// by itself (`self`); `round`: its turns in this session so far, bucketed.
    pub(super) fn side_turn_began(&self, by: &str) {
        let Some(conversation) = self.two_bot_conversation() else { return };
        let level = crate::access::Level::of(conversation::level(&self.hub, &conversation, self.side())).word();
        let round = chats::round(&self.hub.store, &self.cfg.id);
        let kind = conversation::kind(&self.hub, &conversation);
        let properties = serde_json::json!({"kind": kind, "level": level, "round": round, "by": by});
        analytics::capture(
            &self.hub,
            analytics::Event::ConversationTurn,
            properties.as_object().cloned().unwrap_or_default(),
        );
    }

    /// Holds this side session to its conversation's level now, before a turn starts that no queued item brings (the
    /// agent's own after its background work), so a rule changed meanwhile applies.
    pub(super) fn hold_side(&self) {
        if let Some(hold) = self.side_hold() {
            self.hub.ceilings.hold(&self.cfg.id, hold);
        }
    }

    /// How the conversation chat's new session starts, and the session to fork when it is a fork; `None` for any
    /// other chat.
    pub(super) fn conversation_start(&mut self) -> Option<(ConversationStart, Option<String>)> {
        let failed = std::mem::take(&mut self.fork_failed);
        self.two_bot_conversation()?;
        // The home session of the side: the bot's own chat's, or the thread's own. One on a fallback agent's can't be
        // forked: the request fails and it starts new.
        let own = || self.hub.store.bot(self.side()).ok().flatten().and_then(|row| row.session_id);
        let start = if failed {
            ConversationStart::Failed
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
        forked.then(|| NoteKind::ForkedChat.element().ours(format!("{FORKED}\n\n{}", context::GROUP)).to_string())
    }
}
