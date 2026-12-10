//! `<codync_note>`: Codync's own word to the agent, one kind at a time.

use super::{Element, Tag};

/// What a `<codync_note>` is about, its `kind` attribute (tests and the fake agents tell notes apart by it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// The host restarted and cut the agent's turn off.
    Restart,
    /// What other bots asked this one in their conversations, which its own chat didn't see.
    Conversations,
}

impl NoteKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::Conversations => "conversations",
        }
    }
}

/// `text`, Codync's own words, as a `<codync_note kind="…">`.
pub fn note(kind: NoteKind, text: &str) -> String {
    Element::new(Tag::CodyncNote).attr("kind", kind.name()).ours(text).to_string()
}
