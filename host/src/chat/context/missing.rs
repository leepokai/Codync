//! The paragraphs a session's frozen instructions may predate: a host update added or changed them since they were
//! rendered. They are told once with the session's next message, as one `<warm_patch kind="instructions">`, then not
//! again until its instructions are rendered anew or a compaction may have dropped them (`Snapshot::told`).

use serde::{Deserialize, Deserializer, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// That the user's own settings come first ([`super::PRECEDENCE`]): in every chat a bot works in.
    Precedence,
    /// How to talk to the user and share files ([`crate::chat::outbox::instructions`]): the bot's own `chat` server
    /// only points to it (`outbox::BOT_SERVER`).
    Messages,
    /// Coming back later (`routines::BRIEF`).
    FollowUp,
    /// The bot's box (`work::BRIEF`).
    Work,
    /// How the bot's own chat tells its conversations apart ([`super::OWN_CHAT`]): the tag a user message comes in,
    /// another bot's reply. Changed with the prompts' XML tags (docs/architecture/prompt-format.md).
    Conversations,
}

impl Missing {
    /// The paragraphs `owed`, as the one warm patch that tells them; none when nothing is owed.
    pub fn patch(owed: &[Self]) -> Option<String> {
        let sections: Vec<String> = owed.iter().map(|m| m.section()).collect();
        (!sections.is_empty())
            .then(|| crate::prompt::PatchKind::Instructions.element().ours(sections.join("\n\n")).to_string())
    }

    /// The paragraph under its heading, as the instructions hold it.
    pub fn section(self) -> String {
        let paragraph = match self {
            Self::Precedence => super::PRECEDENCE.to_owned(),
            Self::Messages => crate::chat::outbox::instructions(false),
            Self::FollowUp => crate::routines::BRIEF.to_owned(),
            Self::Work => crate::chat::work::BRIEF.to_owned(),
            Self::Conversations => super::OWN_CHAT.to_owned(),
        };
        let heading = match self {
            Self::Precedence => "The user's settings come first",
            Self::Messages => "Messages",
            Self::FollowUp => "Coming back later",
            Self::Work => "Background work",
            Self::Conversations => "Other conversations",
        };
        super::section(heading, &paragraph)
    }

    /// What `system` lacks: in every chat a bot works in (its own, a group's, a thread's), that the user's own
    /// settings come first; in the bot's own chat (`own_chat`), the rest.
    pub fn of(system: &str, own_chat: bool) -> Vec<Self> {
        let messages = crate::chat::outbox::instructions(false);
        // Instructions rendered before they had headings open these two with a label and a lowercase letter
        // ("Coming back later: to look…"), so they're matched past their first letter.
        let lacks = [
            (Self::Precedence, super::PRECEDENCE),
            (Self::Messages, messages.as_str()),
            (Self::FollowUp, &crate::routines::BRIEF[1..]),
            (Self::Work, "add_task"),
            (Self::Conversations, &super::OWN_CHAT[1..]),
        ];
        lacks
            .into_iter()
            .filter(|&(m, text)| (own_chat || m == Self::Precedence) && !system.contains(text))
            .map(|(m, _)| m)
            .collect()
    }
}

/// `Snapshot::told` as stored, leaving out a paragraph this build doesn't know, so the snapshot still loads.
pub(super) fn known<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Missing>, D::Error> {
    let told = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(told.into_iter().filter_map(|m| serde_json::from_value(m).ok()).collect())
}
