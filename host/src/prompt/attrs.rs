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
    }
}

values! {
    /// What a `<warm_patch>` is about.
    PatchKind {
        /// The user's other computers the bot may work on (`remote_work::notice`).
        Computers => "computers",
    }
}
