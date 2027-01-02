//! The values of attributes that are states, each an enum named once here: `when` on `<user_words>`, `turn` on
//! `<task_brief>`, `outcome` on `<task_report>` and `<bot_reply>`, `kind` on `<warm_patch>`
//! (docs/architecture/prompt-format.md has each).

/// Declares an attribute's values from one list: the enum, and each value's name in the prompt.
macro_rules! values {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident => $value:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$vdoc])* $variant,)*
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                match self {
                    $(Self::$variant => $value,)*
                }
            }
        }
    };
}

values! {
    /// When the user said the words in a `<user_words>`.
    When {
        /// They led to the task.
        Asked => "asked",
        /// Since the task was added.
        Since => "since",
        /// In the task's thread, while it worked.
        InThread => "in_thread",
        /// On a voice call.
        OnCall => "on_call",
    }
}

values! {
    /// Which of a thread's turns a `<task_brief>` starts.
    Turn {
        /// The thread's first.
        First => "first",
        /// The next task, in the same session.
        Next => "next",
        /// A thread the user opened.
        Opened => "opened",
        /// The task again, in a new session.
        Resumed => "resumed",
        /// The earlier task the next one goes on from, in a new session.
        Earlier => "earlier",
    }
}

values! {
    /// How a task or a bot's request ended, in a `<task_report>` or `<bot_reply>`.
    Outcome {
        Finished => "finished",
        Failed => "failed",
        /// It ended with a report.
        Reported => "reported",
        /// It ended without one.
        None => "none",
        /// The bot replied.
        Replied => "replied",
        /// It had nothing to add.
        Passed => "passed",
        /// Work it handed out for it still runs: its answer comes later.
        UnderWay => "under_way",
    }
}

values! {
    /// What a `<warm_patch>` is about: one kind of what a session opened with, changed since and not yet folded back
    /// into its instructions (docs/architecture/agent-prompt-and-cache.md#5-warm-patch).
    PatchKind {
        /// The bot's memory files changed, or a change of its own was put back (`chat::memory::change_notice`).
        Memory => "memory",
        /// A memory switch turned: shared memory, remembering the user, Codync's memory.
        MemorySwitch => "memory_switch",
        /// The bot's name, description, skills, projects or role (`chat::context::profile_update`).
        Profile => "profile",
        /// Paragraphs of Codync's instructions the session's opening predates (`chat::context::Missing`).
        Instructions => "instructions",
        /// The user's other computers the bot may work on (`remote_work::notice`).
        Computers => "computers",
        /// The bot's connectors: turned on, paused or back, with tools that arrive later (`market::told`).
        Connectors => "connectors",
        /// A setting the agent reads when it starts, which waits for the cache to go: said by a `rebase` that folds it
        /// in, nothing told (docs/features/context-and-memory/changes-in-a-session.md).
        Settings => "settings",
    }
}

impl PatchKind {
    /// An empty `<warm_patch kind="…">`, for its lines to go in (`Element::ours`, `Element::data`).
    pub fn element(self) -> super::Element {
        super::Element::new(super::Tag::WarmPatch).attr("kind", self)
    }
}
