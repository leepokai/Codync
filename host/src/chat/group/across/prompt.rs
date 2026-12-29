//! What a bot here reads for its turn in another computer's group. The owner sends data ([`Wanted`]); the words around
//! it are this computer's, and what others said there goes in as outside words.

use crate::chat::group::PASS;
use crate::chat::team::caution;
use crate::prompt::{Element, Tag};
use codync_agent::acp::truncate;
use codync_network::Access;
use serde::Deserialize;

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
}

impl Line {
    fn element(&self) -> Element {
        let message = Element::new(Tag::RoomMessage).attr("from", &self.from);
        let message = if self.asks { message.attr("for_you", "yes") } else { message };
        let quoted = self
            .quotes
            .as_ref()
            .map(|words| Element::new(Tag::ReplyingTo).ours("This replies to:").data(&truncate(words, QUOTE_BYTES)));
        message.children(quoted.as_ref()).data(&truncate(&self.text, LINE_BYTES))
    }
}

impl Wanted {
    pub fn asks_something(&self) -> bool {
        self.messages.iter().any(|line| line.asks)
    }

    /// The prompt of `me`'s turn in `group` on `computer`, held to `access`.
    /// `at`: what `search_history` finds the group by.
    // interface-text-ok: the bot reads it
    pub fn prompt(&self, me: &str, group: &str, at: &str, computer: &str, access: Access) -> String {
        let intro = format!(
            "It's your turn in the group below, which the user has on another of their computers and takes part in. You \
             see its newest messages each time. Your final message goes into the group as yours, and nothing else you \
             do here does.{}",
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
        let room = newest.iter().fold(room, |room, line| room.child(&line.element()));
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
