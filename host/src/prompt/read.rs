//! Reading a rendered prompt back: the words in it that aren't Codync's.

use super::Tag;

/// The tags that hold Codync's notes about a message rather than its words: the message it replies to, a picked
/// skill, its files.
const PASSED_OVER: [Tag; 3] = [Tag::ReplyingTo, Tag::CodyncNote, Tag::Attachments];

/// The first line of `text`'s own words, trimmed: past the tags around them and the notes before them; a note's own
/// line when it holds nothing else. `None` when it has no words at all.
pub fn first_words(text: &str) -> Option<&str> {
    let mut skipping = None;
    let mut words = text.lines().map(str::trim).filter(|line| {
        let tag = Tag::of_line(line);
        if let Some(open) = skipping {
            skipping = (tag != Some((open, true))).then_some(open);
            return false;
        }
        match tag {
            Some((tag, false)) if PASSED_OVER.contains(&tag) => {
                skipping = Some(tag);
                false
            }
            Some(_) => false,
            None => !line.is_empty(),
        }
    });
    words.next().or_else(|| text.lines().map(str::trim).find(|l| !l.is_empty() && Tag::of_line(l).is_none()))
}
