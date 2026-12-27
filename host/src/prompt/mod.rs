//! The text the host adds to an agent prompt, as XML tags: the one place a tag is named or rendered
//! (docs/architecture/prompt-format.md; `tools/repo-lint.mjs`'s `prompt-format` check holds the rest of the host to
//! it). A feature writes its sentences and puts them in an [`Element`]: Codync's own words with `ours`, outside words
//! with `data` (escaped, so they can't close the tag or pass for Codync), the riskiest ones also `guard`ed by a
//! [`Nonce`]. A message that starts with `/` (a slash command) is never wrapped: the agent reads the command only
//! from its first character.

mod attrs;
mod element;
mod escape;
mod note;
mod read;
mod tag;
#[cfg(test)]
mod tests;

pub use attrs::{Outcome, PatchKind, Turn, When};
pub use element::{Element, Nonce};
pub use escape::data as escape;
pub use note::{NoteKind, note};
pub use read::first_words;
pub use tag::Tag;
