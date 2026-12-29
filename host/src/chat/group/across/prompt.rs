//! What a bot here reads for its turn in another computer's group. The owner sends data ([`Wanted`]); the words around
//! it are this computer's, and what others said there goes in as outside words.

use super::files::{self, Named};
use crate::chat::group::PASS;
use crate::chat::team::caution;
use crate::chat::uploads::{self, MAX_FILE};
use crate::prompt::{Element, Tag};
use codync_agent::acp::truncate;
use codync_network::Access;
use serde::Deserialize;
use std::path::Path;

/// The most messages of the group a turn reads.
const MAX_LINES: usize = 24;
/// The most others it is told of.
const MAX_PARTIES: usize = 50;
/// How much of one message it reads.
const LINE_BYTES: usize = 8_000;
/// How much of one that is quoted.
const QUOTE_BYTES: usize = 1_000;

/// A turn as the group's owner describes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    /// What the group is for.
    #[serde(default)]
    about: String,
    /// Who else takes part.
    #[serde(default)]
    with: Vec<Party>,
    /// The newest messages there, oldest first.
    messages: Vec<Line>,
    /// How many came before those.
    #[serde(default)]
    earlier: u64,
    /// Others answer the same at this time.
    #[serde(default)]
    apart: bool,
    /// Those have answered by now: it speaks last.
    #[serde(default)]
    last: bool,
}

#[derive(Deserialize)]
struct Party {
    name: String,
    #[serde(default)]
    about: String,
}

impl Party {
    fn line(&self) -> String {
        match self.about.trim() {
            "" => format!("- {}", self.name),
            about => format!("- {} ({about})", self.name),
        }
    }
}

#[derive(Deserialize)]
struct Line {
    /// Who said it: a name, or `user`.
    from: String,
    text: String,
    /// The words of the message it answers.
    quotes: Option<String>,
    /// It is what the turn answers.
    #[serde(default)]
    asks: bool,
    /// What the user sent with it.
    #[serde(default)]
    files: Vec<Named>,
}

impl Line {
    /// The message, with its files that are under `root`.
    fn element(&self, root: &Path) -> Element {
        let message = Element::new(Tag::RoomMessage).attr("from", &self.from);
        let message = if self.asks { message.attr("for_you", "yes") } else { message };
        let quoted = self
            .quotes
            .as_ref()
            .map(|words| Element::new(Tag::ReplyingTo).ours("This replies to:").data(&truncate(words, QUOTE_BYTES)));
        let (mut here, mut away) = (Vec::new(), Vec::new());
        for file in &self.files {
            match file.at(root) {
                Some(path) => here.push(path),
                None => away.push(&file.name),
            }
        }
        let attached = (!here.is_empty()).then(|| uploads::files(&here));
        let message = message.children(quoted.as_ref()).data(&truncate(&self.text, LINE_BYTES));
        away.into_iter().fold(message.children(attached.as_ref()), |message, name| {
            message.ours("A file that isn't on this computer:").data(&truncate(name, QUOTE_BYTES))
        })
    }
}

impl Wanted {
    /// The files a turn reads that aren't under `root` yet: the newest that come to no more than one message may bring.
    pub fn missing(&self, root: &Path) -> Vec<Named> {
        let newest = self.messages.iter().rev().flat_map(|line| &line.files).take(files::MOST);
        let mut left = MAX_FILE;
        let fits = newest.filter(|file| {
            let fits = file.size <= left;
            left -= if fits { file.size } else { 0 };
            fits
        });
        fits.filter(|file| file.at(root).is_none()).cloned().collect()
    }

    pub fn asks_something(&self) -> bool {
        self.messages.iter().any(|line| line.asks)
    }

    /// The prompt of `me`'s turn in `group` on `computer`, held to `access`.
    /// `at`: what `search_history` finds the group by. `root`: where its files are here.
    // interface-text-ok: the bot reads it
    pub fn prompt(&self, me: &str, group: &str, at: &str, computer: &str, access: Access, root: &Path) -> String {
        let intro = format!(
            "It's your turn in the group below, which the user has on another of their computers and takes part in. You \
             see its newest messages each time. Your final message goes into the group as yours, and so does a \
             file you share with send_file; nothing else you do here does.{}",
            caution(access)
        );
        let room = Element::new(Tag::GroupChat).attr("name", group).attr("computer", computer);
        let room = if self.about.trim().is_empty() { room } else { room.data(self.about.trim()) };
        let room = room.ours("Taking part:").data(&format!("- {me} (you)"));
        let room = self.with.iter().take(MAX_PARTIES).fold(room, |room, party| room.data(&party.line()));
        let room = room.ours("- the user").ours("The newest messages there (oldest first):");
        let room = if self.earlier > 0 {
            room.ours(format!(
                "{} earlier ones aren't shown: search_history with where \"{at}\" \
                 reads them.",
                self.earlier
            ))
        } else {
            room
        };
        let newest = &self.messages[self.messages.len().saturating_sub(MAX_LINES)..];
        let room = newest.iter().fold(room, |room, line| room.child(&line.element(root)));
        let mut then = vec!["Answer what is marked for_you.".to_owned()];
        if self.apart {
            then.push(
                "Others there answer it at this time too: say your own part, without waiting for them.".to_owned(),
            );
        }
        if self.last {
            then.push("The others have answered it: speak last, and sum up what it comes to.".to_owned());
        }
        then.push(format!("Reply exactly \"{PASS}\" when you have nothing to add."));
        [intro, room.to_string(), then.join(" ")].join("\n\n")
    }
}
