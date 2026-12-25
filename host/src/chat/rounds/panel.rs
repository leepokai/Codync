//! Who answers what the user writes on a page (docs/features/groups-and-replies.md#who-answers): those they tag, by
//! `@name` or by answering a message of theirs, else one alone, the last that spoke there. Of several, the one tagged last
//! goes last and reads the rest, who answer at the same time ([`Panel`]).

use super::{Due, Pages};
use crate::analytics::{self, Event};
use crate::chat::group::{self, chats};
use crate::chat::work;
use crate::hub::Hub;
use crate::store::rounds::{Change, Panel, Picked, Seated, Stands};
use crate::store::{BotConfig, EntryKind, Lane};
use anyhow::Result;
use serde_json::{Value, json};

/// What an `@` in a message may name: a side, by its place in the list, or everybody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tag {
    Side(usize),
    Everyone,
}

/// The sides of `page` as a message there names them: a thread by its task, not by its bot's name.
fn named(hub: &Hub, page: &BotConfig) -> Vec<(String, String)> {
    let sides = group::members(hub, page).into_iter();
    sides.map(|side| (work::side_name(&hub.store, &side), side.id)).map(|(name, id)| (id, name)).collect()
}

/// Ways to tag whoever goes by `name`: all of it, without spaces, or its first word (lowercased).
fn handles(name: &str) -> Vec<String> {
    let lower = name.trim().to_lowercase();
    let first = lower.split_whitespace().next().unwrap_or_default().to_owned();
    let mut out = vec![lower.split_whitespace().collect::<String>(), first, lower];
    out.retain(|handle| !handle.is_empty());
    out
}

/// Whom each `@` in `text` names, in order. The longest name that fits counts, so `@Ada Two` is not Ada One too; one that
/// several go by names them all.
fn tags(text: &str, names: &[String]) -> Vec<Tag> {
    let text = text.to_lowercase();
    let handles: Vec<(Tag, String)> = names
        .iter()
        .enumerate()
        .flat_map(|(at, name)| handles(name).into_iter().map(move |handle| (Tag::Side(at), handle)))
        .chain(["all", "everyone"].map(|handle| (Tag::Everyone, handle.to_owned())))
        .collect();
    let mut found = Vec::new();
    for (at, _) in text.match_indices('@') {
        let rest = &text[at + 1..];
        // A CJK name is often followed straight by the message, so only more of a Latin word ends a match early.
        let ends = |handle: &str| {
            rest.strip_prefix(handle)
                .is_some_and(|after| !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        };
        let fits: Vec<&(Tag, String)> = handles.iter().filter(|(_, handle)| ends(handle)).collect();
        let longest = fits.iter().map(|(_, handle)| handle.len()).max().unwrap_or_default();
        for (tag, _) in fits.into_iter().filter(|(_, handle)| handle.len() == longest) {
            if found.last() != Some(tag) {
                found.push(*tag);
            }
        }
    }
    found
}

/// Whom the user's message `data` is for among `sides` (id and name), and how that was picked: those who answer now, the
/// one that goes last at the end, and who takes it after them. `card`: whose card waits there, `spoke`: who spoke last.
fn answerers(
    sides: &[(String, String)],
    data: &Value,
    card: Option<&str>,
    spoke: Option<&str>,
) -> (Picked, Vec<String>, Vec<String>) {
    let ids: Vec<&str> = sides.iter().map(|(id, _)| id.as_str()).collect();
    let names: Vec<String> = sides.iter().map(|(_, name)| name.clone()).collect();
    let there = |id: Option<&str>| id.filter(|id| ids.contains(id)).map(str::to_owned);
    // Answering a message of a side's tags it, before anything typed.
    let mut tagged: Vec<String> = there(data["replyTo"]["author"].as_str()).into_iter().collect();
    let mut everyone = false;
    for tag in tags(data["text"].as_str().unwrap_or_default(), &names) {
        match tag {
            Tag::Everyone => everyone = true,
            // Tagged twice, the later one says where it goes.
            Tag::Side(at) => {
                tagged.retain(|id| *id != ids[at]);
                tagged.push(ids[at].to_owned());
            }
        }
    }
    let first = || there(card).or_else(|| there(spoke)).or_else(|| there(ids.first().copied()));
    if everyone {
        let last = tagged.last().cloned().or_else(first);
        let mut all: Vec<String> =
            ids.iter().map(|id| (*id).to_owned()).filter(|id| Some(id) != last.as_ref()).collect();
        all.extend(last);
        return (Picked::Everyone, all, Vec::new());
    }
    if !tagged.is_empty() {
        return (Picked::Named, tagged, Vec::new());
    }
    let first = first();
    let then = ids.iter().map(|id| (*id).to_owned()).filter(|id| Some(id) != first.as_ref()).collect();
    (Picked::Nobody, first.into_iter().collect(), then)
}

/// Who answers the user's message `data` on `page`: of nobody tagged, whoever's card waits there before the one that
/// spoke last.
pub(super) struct Asked {
    picked: Picked,
    seats: Vec<String>,
    then: Vec<String>,
}

impl Asked {
    pub fn of(hub: &Hub, page: &BotConfig, data: &Value) -> Result<Self> {
        let spoke = hub.store.spoke_last(&page.id)?;
        let card = super::cards::newest(hub, &page.id);
        let (picked, seats, then) = answerers(&named(hub, page), data, card.as_deref(), spoke.as_deref());
        Ok(Self { picked, seats, then })
    }

    /// As it is kept with the message, entry `words` at `seq`.
    pub fn panel(self, words: String, seq: i64) -> Panel {
        Panel::new(words, seq, self.picked, &self.seats, self.then)
    }
}

/// The turns still to come on `panel`, the one that goes last at the end.
pub(super) fn due(panel: &Panel) -> impl Iterator<Item = Due> {
    let waits = panel.seats.iter().filter(|seat| seat.stands == Stands::Waits);
    waits.map(|seat| Due::for_user(&seat.side, panel))
}

/// Who takes part in `page` now.
pub(super) fn members(hub: &Hub, page: &str) -> Vec<String> {
    chats::group(&hub.store, page).map(|page| page.members).unwrap_or_default()
}

/// Writes how `side`'s turn on the user's messages `words` in round `n` of `page` went ([`Change::seated`]), and that
/// nobody had anything to add once all of those asked passed. `there`: who takes part now.
pub(super) fn went(
    c: &mut Change<'_>,
    there: &[String],
    (page, n): (&str, i64),
    side: &str,
    words: &[String],
    stands: Stands,
) -> Result<Seated> {
    let seated = c.seated((page, n), side, words, stands, |next| there.iter().any(|m| m == next))?;
    for panel in &seated.over {
        if panel.seats.iter().all(|seat| seat.stands == Stands::Passed) {
            let data = json!({"text": NOBODY, "style": "info"});
            c.add(&Lane::main(page), EntryKind::Notice, c.max_turn(page)?, &data)?;
        }
    }
    Ok(seated)
}

/// The page's line when nobody had anything to add.
const NOBODY: &str = "Nobody had anything to add.";

/// What follows once that is written: whoever takes a message now has a turn coming, and what is over counts.
pub(super) fn goes_on(hub: &Hub, pages: &mut Pages, page: &str, seated: &Seated) {
    let round = hub.store.open_round(page).ok().flatten();
    for (words, next) in &seated.next {
        if let Some(panel) = round.as_ref().and_then(|round| round.panel(words)) {
            pages.page(page).add(Due::for_user(next, panel));
        }
    }
    for panel in &seated.over {
        let count = |of: Stands| panel.seats.iter().filter(|seat| seat.stands == of).count();
        let properties = json!({
            "picked": panel.picked, "asked": panel.seats.len(), "answered": count(Stands::Answered),
            "passed": count(Stands::Passed), "failed": count(Stands::Failed), "leftOut": count(Stands::LeftOut),
        });
        analytics::capture(hub, Event::GroupAnswered, properties.as_object().cloned().unwrap_or_default());
    }
}

/// [`went`] and [`goes_on`], for a turn that never ran.
pub(super) fn never_went(hub: &Hub, page: &str, side: &str, words: &[String], stands: Stands) {
    if words.is_empty() {
        return;
    }
    let mut pages = hub.rounds.locked();
    let Some(round) = hub.store.open_round(page).ok().flatten() else { return };
    let there = members(hub, page);
    match hub.change_rounds(|c| went(c, &there, (page, round.n), side, words, stands)) {
        Ok(seated) => {
            goes_on(hub, &mut pages, page, &seated);
            super::go(hub, &mut pages, page);
        }
        Err(error) => {
            crate::analytics::errors::host_error!(hub, "couldn't note who answers next", error: &error, page);
        }
    }
}

/// Whether `text`, which `side` ended a turn on `page` with, tags another side there, whom that wakes no more
/// (`stray_mention`).
pub(super) fn strays(hub: &Hub, page: &BotConfig, side: &str, text: &str) -> bool {
    let sides = named(hub, page);
    let names: Vec<String> = sides.iter().map(|(_, name)| name.clone()).collect();
    tags(text, &names).into_iter().any(|tag| match tag {
        Tag::Everyone => true,
        Tag::Side(at) => sides[at].0 != side,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDES: [(&str, &str); 4] = [("a", "Ada"), ("b", "Ben Two"), ("c", "Cleo"), ("d", "小明")];

    fn who(data: &Value, card: Option<&str>, spoke: Option<&str>) -> (Picked, String, String) {
        let sides: Vec<_> = SIDES.iter().map(|(id, name)| ((*id).to_owned(), (*name).to_owned())).collect();
        let (picked, now, then) = answerers(&sides, data, card, spoke);
        (picked, now.join(" "), then.join(" "))
    }

    #[test]
    fn the_one_tagged_last_goes_last() {
        let tagged = |text: &str| who(&json!({"text": text}), None, Some("c")).1;
        for (text, asked) in [
            ("@Ada what do you say?", "a"),
            ("@Ada @Ben @Cleo which one?", "a b c"),
            ("@cleo, @ben two and @ada: which one?", "c b a"),
            ("@Ada @Ben @Ada", "b a"),
            ("@all which one?", "a b d c"),
            ("@everyone @Ben", "a c d b"),
            ("@Ben @all", "a c d b"),
            ("@小明你看", "d"),
        ] {
            assert_eq!(tagged(text), asked, "{text}");
        }
        assert_eq!(who(&json!({"text": "@all"}), None, None).1, "b c d a", "nobody spoke yet: the first in the list");
    }

    #[test]
    fn answering_a_message_tags_its_author_before_what_is_typed() {
        let reply = |text: &str| who(&json!({"text": text, "replyTo": {"author": "b"}}), None, Some("c"));
        assert_eq!(reply("why?"), (Picked::Named, "b".into(), String::new()));
        assert_eq!(reply("@Ada do you agree?").1, "b a");
        assert_eq!(reply("@Ada @Ben and you?").1, "a b", "typed too, it goes where it was typed");
        assert_eq!(reply("@all").1, "a c d b");
    }

    #[test]
    fn of_nobody_tagged_one_answers_and_the_others_come_after_it() {
        let plain = |card, spoke| who(&json!({"text": "what do you think? me@example.com"}), card, spoke);
        assert_eq!(plain(None, None), (Picked::Nobody, "a".into(), "b c d".into()));
        assert_eq!(plain(None, Some("c")).1, "c");
        assert_eq!(plain(None, Some("gone")).1, "a", "the last to speak left");
        assert_eq!(plain(Some("b"), Some("c")).1, "b", "its card waits for these words");
    }

    #[test]
    fn a_tag_names_the_longest_name_that_fits() {
        let names = ["Ada One", "Ada Two", "Al"].map(str::to_owned);
        assert_eq!(tags("@Ada Two and @alice", &names), [Tag::Side(1)]);
        assert_eq!(tags("@adaone", &names), [Tag::Side(0)]);
        assert_eq!(tags("@ada", &names), [Tag::Side(0), Tag::Side(1)], "both go by it");
    }
}
