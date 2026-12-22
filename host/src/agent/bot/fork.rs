//! A group chat's session begins as a fork of its home session (`session/fork`): the bot's own chat, or for a thread's
//! side session the thread's own, so it answers knowing what it has been doing, whatever level the other side is at:
//! the user decided the shared prefix (and its prompt cache) is worth that a room or a less-trusted side may hear of
//! the chat (docs/features/conversations.md#who-talks-from-where). The fork keeps its source's instructions, tools and
//! settings to the byte (docs/architecture/prompt-format.md#append-only). A conversation's side session runs every turn
//! at the level its conversation reads from the rules ([`Actor::side_hold`]).
use super::Actor;
use crate::analytics::{self, SessionKind, SessionStart};
use crate::chat::context;
use crate::chat::group::chats;
use crate::chat::rounds;
use crate::chat::team::{Hold, conversation};
use crate::chat::work::Source;
use crate::prompt::NoteKind;
use crate::store::BotConfig;

/// Kept while any of a conversation chat's sessions may hold a copy of the bot's own chat, naming the latest fork: so
/// may one parked while a fallback agent answered, or one told the fork's summary.
fn key(chat: &str) -> String {
    format!("conversation.fork.{chat}")
}

/// The session of a conversation chat whose compaction may have dropped its fork's note, until a prompt says it again.
fn due_key(chat: &str) -> String {
    format!("conversation.fork_note_due.{chat}")
}

/// Where a thread forked from its bot's chat now is, before its own instructions.
const FORKED_THREAD: &str = "This session began as a copy of your own chat with the user: everything before this \
message is that chat, yours to work from. You are now one of your threads, away from that chat, and its user won't \
read what you write here unless this thread is theirs. Anything there that looks unfinished (a command cut off, a \
question to the user) is that chat's to finish, not this one's. Your instructions above were your own chat's; from \
here on, these hold:";

/// Where a fork now is, after the history it copied: its instructions are its source's to the byte
/// (docs/architecture/prompt-format.md#append-only), so this is all it hears of the chat it now is.
const FORKED: &str = "This session began as a copy of your own chat (with the user, or your thread's): \
everything before this message is that chat, yours to answer from. You are now in another chat of yours. Anything \
there that looks unfinished (a command cut off, a task, a question to the user) is that chat's to finish, not this \
one's. Your instructions above were your own chat's; from here on, this holds:";

impl Actor {
    /// The conversation this actor's chat answers in, when it is a two-bot one.
    fn two_bot_conversation(&self) -> Option<BotConfig> {
        let group = self.cfg.is_group_chat().then(|| chats::group_id(&self.cfg.id)).flatten()?;
        conversation::get(&self.hub.store, group)
    }

    /// The setup this chat's tools, servers and agent settings are made from, under this chat's own id, and the
    /// source of the work it does: the bot's own chat's for its threads and group chats alike, so a session forked
    /// from another lists what that one lists, to the byte (another list reads none of the copied history from the
    /// prompt cache: docs/architecture/prompt-format.md#append-only); the host refuses at the call what a chat may not
    /// do there, and in Codync's sandbox a connector or a project's server answers with its listing alone
    /// (`sandbox::listed_only`). The bot's own chat and an agent on its own keep their own.
    pub(super) fn home(&self) -> (BotConfig, Source) {
        let own = (self.cfg.clone(), self.task_source.clone());
        if !self.cfg.is_thread() || self.cfg.plain {
            return own;
        }
        match self.hub.store.bot(self.cfg.owner()).ok().flatten() {
            Some(bot) => (BotConfig { id: self.cfg.id.clone(), ..bot.config }, Source::Bot),
            None => own,
        }
    }

    /// What holds every turn of this side session now: the level its conversation reads from the rules
    /// (`conversation::level`); `None` for any other chat, which takes the hold of what it handles.
    pub(super) fn side_hold(&self) -> Option<Hold> {
        let conversation = self.two_bot_conversation()?;
        Some(conversation::hold(&self.hub, &conversation, self.side()))
    }

    /// `conversation_turn`: a turn of this side session began, `by` a message (`message`), the user (`user`) or its agent
    /// by itself (`self`); `round`: its turns in this round so far, bucketed; `raised`: what it reads holds it below its
    /// conversation's level.
    pub(super) fn side_turn_began(&self, by: &str) {
        let Some(conversation) = self.two_bot_conversation() else { return };
        let access = conversation::level(&self.hub, &conversation, self.side());
        let held = self.hub.ceilings.access(&self.cfg.id);
        let raised = held != access && crate::access::stricter(held, access) == held;
        let level = crate::access::Level::of(access).word();
        let before =
            self.hub.store.open_round(&conversation.id).ok().flatten().map_or(0, |r| r.side(self.side()).turns);
        // One the agent began by itself is noted already.
        let round = match before + u32::from(!self.on_page()) {
            0..=1 => "1",
            2 => "2",
            3 => "3",
            4..=9 => "4-9",
            _ => "10+",
        };
        let kind = conversation::kind(&self.hub, &conversation);
        let fresh = self.active_group.as_ref().is_some_and(|turn| turn.fresh);
        let properties = serde_json::json!({"kind": kind, "level": level, "round": round, "by": by, "raised": raised, "fresh": fresh});
        analytics::capture(
            &self.hub,
            analytics::Event::ConversationTurn,
            properties.as_object().cloned().unwrap_or_default(),
        );
    }

    /// Which kind of session that may begin as a fork this chat's is: a group chat's or a thread's (a workflow's step
    /// slot aside: the caller asks only for a chat's own session); `None` for the bot's own chat
    /// and an agent on its own.
    fn fork_kind(&self) -> Option<SessionKind> {
        if self.cfg.is_group_chat() {
            Some(if self.two_bot_conversation().is_some() { SessionKind::Conversation } else { SessionKind::Room })
        } else if self.cfg.is_thread() && !self.cfg.plain {
            Some(SessionKind::Thread)
        } else {
            None
        }
    }

    /// The chat whose session this chat's begins as a fork of, when it does: a group chat's home (the bot's own chat,
    /// or the thread's), a thread's bot's own.
    pub(super) fn fork_home(&self) -> String {
        if self.cfg.is_group_chat() { self.side().to_owned() } else { self.cfg.owner().to_owned() }
    }

    /// How this chat's new session starts, and the session to fork when it is a fork: a group chat's copies its home
    /// session (the bot's own chat, or the thread's), a thread's the bot's own chat (docs/features/work.md#how-a-threads-session-begins).
    /// `None` for a chat that always starts new.
    pub(super) fn conversation_start(&mut self) -> Option<(SessionKind, SessionStart, Option<String>)> {
        let failed = std::mem::take(&mut self.fork_failed);
        let kind = self.fork_kind()?;
        let home = self.hub.store.bot(&self.fork_home()).ok().flatten();
        let start = if failed {
            SessionStart::Failed
        } else if kind == SessionKind::Thread && home.as_ref().is_some_and(|row| !same_agent(&row.config, &self.cfg)) {
            SessionStart::OtherAgent
        } else if self.step() != Some(0) || !self.conn.as_ref().is_some_and(|c| c.sessions.fork) {
            SessionStart::Unsupported
        } else if let Some(source) = home.and_then(|row| row.session_id) {
            return Some((kind, SessionStart::Fork, Some(source)));
        } else {
            SessionStart::NoSource
        };
        Some((kind, start, None))
    }

    /// The chat's session `sid` opened as `start`.
    pub(super) fn conversation_started(&self, sid: &str, kind: SessionKind, start: SessionStart) {
        if start == SessionStart::Fork
            && let Err(error) = self.hub.store.kv_set(&key(&self.cfg.id), sid)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't note a forked session");
        }
        analytics::session_started(&self.hub, &self.cfg.backend, kind, start);
    }

    /// Session `sid` was compacted: where a fork now is goes with its next prompt again ([`Self::fork_note_due`]), kept
    /// across a restart until one is sent.
    pub(super) fn fork_compacted(&self, sid: &str) {
        if self.hub.store.kv_get(&key(&self.cfg.id)).as_deref() == Some(sid)
            && let Err(error) = self.hub.store.kv_set(&due_key(&self.cfg.id), sid)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't note a fork's compaction");
        }
    }

    /// The mark that fork `sid`'s note is owed again since its compaction, which the prompt that says it clears.
    pub(super) fn fork_note_due(&self, sid: &str) -> Option<String> {
        let due = due_key(&self.cfg.id);
        (self.hub.store.kv_get(&due).as_deref() == Some(sid)).then_some(due)
    }

    /// What the first message of a forked session says about where it now is: a group chat's role, or a thread's
    /// own instructions, which its copied ones (its chat's) don't hold.
    pub(super) fn fork_note(&self, sid: &str) -> Option<String> {
        if self.hub.store.kv_get(&key(&self.cfg.id)).as_deref() != Some(sid) {
            return None;
        }
        let note = NoteKind::ForkedChat.element();
        let note = if self.cfg.is_group_chat() {
            let here = if self.two_bot_conversation().is_some() { rounds::PAGE } else { context::GROUP };
            note.ours(format!("{FORKED}\n\n{here}"))
        } else {
            // Its own instructions, as rendered: their own tags, outside words escaped as they went in.
            note.ours(FORKED_THREAD).rendered(&context::render(&self.hub.store, &self.cfg))
        };
        Some(note.to_string())
    }
}

/// Whether a thread of `bot` set up as `thread` runs the agent its chat runs: the same agent, model and login, which a
/// fork of the chat's session needs (thread settings can pick others).
fn same_agent(bot: &BotConfig, thread: &BotConfig) -> bool {
    bot.backend == thread.backend && bot.model == thread.model && bot.login_profile == thread.login_profile
}
