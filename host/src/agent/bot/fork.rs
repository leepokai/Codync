//! A group chat's session begins as a fork of its home session (`session/fork`): the bot's own chat, or for a thread's
//! side session the thread's own, so it answers knowing what it has been doing, whatever level the other side is at:
//! the user decided the shared prefix (and its prompt cache) is worth that a room or a less-trusted side may hear of
//! the chat (docs/plans/conversations.md#who-talks-from-where). The fork keeps its source's instructions, tools and
//! settings to the byte (docs/architecture/prompt-format.md#append-only). A conversation's side session runs every turn
//! at the level its conversation reads from the rules ([`Actor::side_hold`]).
use super::Actor;
use crate::analytics::{self, SessionKind, SessionStart};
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

/// Where a thread forked from its bot's chat now is, before its own instructions.
const FORKED_THREAD: &str = "This session began as a copy of your own chat with the user: everything before this \
message is that chat, yours to work from. You are now one of your threads, away from that chat, and its user won't \
read what you write here unless this thread is theirs. Anything there that looks unfinished (a command cut off, a \
question to the user) is that chat's to finish, not this one's. Your instructions above were your own chat's; from \
here on, these hold:";

/// Where a fork now is, after the history it copied: its instructions are its source's to the byte
/// (docs/architecture/prompt-format.md#append-only), so this is all it hears of the chat it now is.
const FORKED: &str = "This session began as a copy of your own chat (with the user, or your thread's): \
everything before this message is that chat, yours to answer from. You are now in a group chat: a room, or your \
conversation with another bot or thread. Anything there that looks unfinished (a command cut off, a task, a question to the user) is that chat's \
to finish, not this one's. Your instructions above were your own chat's; from here on, this holds:";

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
    /// do there. A sandboxed thread (and a side session of one) keeps its own, fewer on purpose; so do the bot's own
    /// chat and an agent on its own.
    pub(super) fn home(&self) -> (BotConfig, Source) {
        let own = (self.cfg.clone(), self.task_source.clone());
        if !self.cfg.is_thread() || self.cfg.plain {
            return own;
        }
        let row = |id: &str| self.hub.store.bot(id).ok().flatten().map(|row| row.config);
        let thread = if self.cfg.is_thread_side() {
            row(self.side())
        } else {
            (!self.cfg.is_group_chat()).then(|| self.cfg.clone())
        };
        if let Some(thread) = thread
            .filter(|t| t.plan || crate::sandbox::Profile::of_in(&self.hub.store, t) != crate::sandbox::Profile::Off)
        {
            let source = work::source_of(&self.hub.store, &thread);
            return (BotConfig { id: self.cfg.id.clone(), ..thread }, source);
        }
        match row(self.cfg.owner()) {
            Some(bot) => (BotConfig { id: self.cfg.id.clone(), ..bot }, Source::Bot),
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

    /// Which kind of session that may begin as a fork this chat's is: a group chat's or a thread's (a plan thread and
    /// a workflow's step slot aside: the caller asks only for a chat's own session); `None` for the bot's own chat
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

    /// How this chat's new session starts, and the session to fork when it is a fork: a group chat's copies its home
    /// session (the bot's own chat, or the thread's), a thread's the bot's own chat (docs/features/work.md#how-a-threads-session-begins).
    /// `None` for a chat that always starts new.
    pub(super) fn conversation_start(&mut self) -> Option<(SessionKind, SessionStart, Option<String>)> {
        let failed = std::mem::take(&mut self.fork_failed);
        let kind = self.fork_kind()?;
        let from = if kind == SessionKind::Thread { self.cfg.owner().to_owned() } else { self.side().to_owned() };
        let home = self.hub.store.bot(&from).ok().flatten();
        let start = if failed {
            SessionStart::Failed
        } else if kind == SessionKind::Thread && self.sandboxed_thread() {
            SessionStart::Sandboxed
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

    /// A plan thread, or an outside app's thread in Codync's sandbox: its tools are fewer than its chat's on purpose
    /// (a safety boundary no refusal at the call could hold), so it never copies the chat's session.
    fn sandboxed_thread(&self) -> bool {
        self.cfg.plan || crate::sandbox::Profile::of_in(&self.hub.store, &self.cfg) != crate::sandbox::Profile::Off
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

    /// What the first message of a forked session says about where it now is: a group chat's role, or a thread's
    /// own instructions, which its copied ones (its chat's) don't hold.
    pub(super) fn fork_note(&self, sid: &str) -> Option<String> {
        if self.hub.store.kv_get(&key(&self.cfg.id)).as_deref() != Some(sid) {
            return None;
        }
        let note = NoteKind::ForkedChat.element();
        let note = if self.cfg.is_group_chat() {
            note.ours(format!("{FORKED}\n\n{}", context::GROUP))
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
