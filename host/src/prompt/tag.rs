//! Every XML tag the host puts in an agent prompt. `tools/repo-lint.mjs` reads the tag names from this file (the
//! `Variant => "name",` lines of the `tags!` list): one of them written by hand anywhere else in the host fails its
//! `prompt-format` check.

/// Declares `Tag` from one list, each tag once: its variant, its name in the prompt and what it holds.
macro_rules! tags {
    ($($(#[$doc:meta])* $variant:ident => $name:literal,)*) => {
        /// A tag of the text the host adds to an agent prompt (docs/architecture/prompt-format.md has what each holds).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Tag {
            $($(#[$doc])* $variant,)*
        }

        impl Tag {
            pub const ALL: &[Self] = &[$(Self::$variant),*];

            /// The tag's name in the prompt: the one place each is written.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }
        }
    };
}

tags! {
    /// Codync's own word to the agent: the per-turn reminders, the event box, resume and worktree notes.
    CodyncNote => "codync_note",
    /// A user message in the bot's own chat, with its id.
    UserMessage => "user_message",
    /// The message a user message replies to, inside `UserMessage`.
    ReplyingTo => "replying_to",
    /// A task's brief, as its thread is told it.
    TaskBrief => "task_brief",
    /// The user's own words passed to a thread or bot.
    UserWords => "user_words",
    /// What the bot's chat passed on to a thread: the bot's words, not the user's.
    PassedOn => "passed_on",
    /// What a thread reported when its task ended.
    TaskReport => "task_report",
    /// A thread asking its bot's chat (`ask_chat`).
    ThreadQuestion => "thread_question",
    /// A thread answering its bot's chat.
    ThreadAnswer => "thread_answer",
    /// A message from another thread of the same bot.
    ThreadMessage => "thread_message",
    /// Another bot's reply to `message_bot`.
    BotReply => "bot_reply",
    /// What a side session concluded of its conversation, handed to its home session (`team::conclusion`).
    Conclusion => "conclusion",
    /// Another bot's request, through a workflow.
    BotRequest => "bot_request",
    /// A group's room, holding its `RoomMessage`s.
    GroupChat => "group_chat",
    /// One line of a group's room.
    RoomMessage => "room_message",
    /// A message from an outside app over MCP.
    OutsideApp => "outside_app",
    /// The files a message came with.
    Attachments => "attachments",
    /// What the user answered on a decision card.
    DecisionAnswer => "decision_answer",
    /// The watchdog's word on a thread that looks stuck.
    Watchdog => "watchdog",
    /// A routine run, holding its instruction, progress note and trigger data.
    Routine => "routine",
    /// A routine's saved instruction.
    RoutineInstruction => "routine_instruction",
    /// What a routine's earlier runs noted.
    ProgressNote => "progress_note",
    /// The event that started a routine or workflow (an email, a webhook): outside content.
    TriggerData => "trigger_data",
    /// A workflow step.
    Workflow => "workflow",
    /// Another agent taking over a turn the last one failed.
    Takeover => "takeover",
    /// What the failed agents did before the takeover, inside `Takeover`.
    DoneSoFar => "done_so_far",
    /// A letter from another agent in a network session's mailbox.
    Letter => "letter",
    /// What a new session needs from the chat before it (fallback, a new folder or model, rewind).
    Handoff => "handoff",
    /// What the agents before changed and ran.
    Ledger => "ledger",
    /// What was said while an agent was away, when it comes back.
    CatchUp => "catch_up",
    /// Memory changes in stored history from before warm patches; named only for compaction.
    MemoryUpdate => "memory_update",
    /// Profile changes in stored history from before warm patches; named only for compaction.
    AgentProfileUpdate => "agent_profile_update",
    /// The skills a task should use after its bot's list changes.
    SkillsUpdate => "skills_update",
    /// What changed since the session's instructions, with a turn's message, its `kind` saying what it is about
    /// (`PatchKind`): memory, the profile, instructions, computers, connectors.
    WarmPatch => "warm_patch",
    /// A thread's folder on another computer: its instruction files and skills, as that computer has them.
    RemoteProjectInstructions => "remote_project_instructions",
    /// The chat's recent messages, for a side question about them.
    ChatSnapshot => "chat_snapshot",
    /// A voice call's transcript, for the job that titles it.
    CallTranscript => "call_transcript",
    /// What the voice of a call knows before it speaks: the bot, its memory, its chat.
    CallBackground => "call_background",
    /// Who the bot is: its name and description, the first part of a session's instructions.
    AgentProfile => "agent_profile",
    /// Codync's instructions to a session, one Markdown section each.
    CodyncInstructions => "codync_instructions",
    /// The skills a bot can use.
    BotSkills => "bot_skills",
    /// The bot's memory as a session opens with it: `MEMORY.md` and the index of its notes.
    BotMemory => "bot_memory",
    /// A session's instructions ahead of its first message, for a harness with no system prompt.
    BotProfile => "bot_profile",
}

impl Tag {
    /// The tag a line of a rendered prompt opens or closes (`true`: closes), if it is one of Codync's.
    pub fn of_line(line: &str) -> Option<(Self, bool)> {
        let rest = line.trim_start().strip_prefix('<')?;
        let (rest, closes) = rest.strip_prefix('/').map_or((rest, false), |rest| (rest, true));
        let end = rest.find([' ', '>']).unwrap_or(rest.len());
        Self::ALL.iter().find(|tag| tag.name() == &rest[..end]).map(|&tag| (tag, closes))
    }
}

impl Tag {
    /// The tag's opening, `<name>`: for an agent asked to write one (a conclusion), and tests that look for it.
    pub fn open(self) -> String {
        format!("<{}>", self.name())
    }

    /// The tag's closing, `</name>`.
    pub fn close(self) -> String {
        format!("</{}>", self.name())
    }
}
