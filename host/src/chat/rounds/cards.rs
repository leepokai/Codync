//! A choice card (`request_decision`, `chat::decision`) that a side's fork puts up on its page ([`put_up`]). It keeps the
//! question it was set for, which waits along, but it holds no round: nobody has a turn left to take until the user
//! chooses. Their choice joins the open round or opens one ([`choose`]), and so do the words they write there instead
//! ([`typed`]): a turn of that side reads it. The bot's chat has a copy, which takes a press alone and stands as the card
//! does; a group's card has none, as the user reads the group. A card has no time limit; a Stop there ends it ([`stopped`]), and so does the same side's next card for the same
//! thing.

use super::ask::Heard;
use super::{Due, go, opened_by, watch};
use crate::agent::bot::message_answer;
use crate::analytics;
use crate::chat::decision::{self, ANSWER_WAITS, AnswerWait, Asker, Expiry};
use crate::chat::group::{self, chats};
use crate::chat::team::conversation;
use crate::chat::work::level;
use crate::hub::Hub;
use crate::store::rounds::{Cause, Change, Levels, Question, Round, USER};
use crate::store::{BotConfig, Entry, EntryKind, Lane, now_ms};
use anyhow::{Result, anyhow, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;

/// The field that says which page a card is of, and whose it is there. The copy in the bot's chat names the card and the
/// other side beside that.
const PAGE: &str = "page";

/// The question a card was set for.
const ASKED_FOR: &str = "askedFor";

/// On a message that answers cards of several sides: each one's card, by side.
const ANSWERS: &str = "answersCards";

/// The copy of a card in the bot's chat.
const COPY: &str = "copy";

/// The page and the side of the card `data`, when a fork put it up there.
pub fn place(data: &Value) -> Option<(&str, &str)> {
    let page = &data[PAGE];
    Some((page["id"].as_str()?, page["side"].as_str()?))
}

/// The card itself, where `card` may be its copy.
fn itself(hub: &Hub, card: Entry) -> Result<Entry> {
    match card.data[PAGE]["card"].as_str() {
        Some(id) => decision::pending_card(&hub.store, id),
        None => Ok(card),
    }
}

/// The cards that wait on `page`, oldest first.
fn waiting_on(hub: &Hub, page: &str) -> Vec<Entry> {
    let cards = hub.store.waiting_cards(page).unwrap_or_else(|error| {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't read a page's cards");
        Vec::new()
    });
    cards.into_iter().filter(|card| decision::is_card(card) && place(&card.data).is_some()).collect()
}

/// `side`'s cards that wait on `page`, oldest first.
fn of_side(hub: &Hub, page: &str, side: &str) -> Vec<Entry> {
    let of = |card: &Entry| place(&card.data).is_some_and(|(_, of)| of == side);
    waiting_on(hub, page).into_iter().filter(of).collect()
}

/// Whether a card that was set for `question` waits on the user.
pub(super) fn waits_for(hub: &Hub, question: &Question) -> bool {
    waiting_on(hub, &question.page).iter().any(|card| card.data[ASKED_FOR] == question.id.as_str())
}

/// Whether a card of `side`'s on `page` waits on the user, whose alert it had.
pub(super) fn is_up(hub: &Hub, page: &str, side: &str) -> bool {
    !of_side(hub, page, side).is_empty()
}

/// The side whose card on `page` waits on the user, of several the newest one's.
pub(super) fn newest(hub: &Hub, page: &str) -> Option<String> {
    let card = waiting_on(hub, page).pop()?;
    place(&card.data).map(|(_, side)| side.to_owned())
}

/// Changes a card, and its copy with it.
fn change(c: &mut Change<'_>, card: &Entry, edit: impl Fn(&mut Value)) -> Result<()> {
    let edit = |data: &mut Value| {
        edit(data);
        true
    };
    c.edit(&card.id, edit)?;
    card.data[COPY].as_str().map_or(Ok(()), |copy| c.edit(copy, edit))
}

/// The running turn of `chat`, a side's fork, puts the card `data` up on its page, with a copy in its bot's chat. One it
/// set for the same thing before goes. Refused in a turn (it began at `started_at`) that has one up already. The card.
pub fn put_up(hub: &Hub, chat: &str, mut data: Value, started_at: i64) -> Result<Entry> {
    let (page, side) = chats::place(chat).ok_or_else(|| anyhow!("requires a conversation side"))?;
    let talk = conversation::get(&hub.store, page).ok_or_else(|| anyhow!("not a conversation"))?;
    let me = hub.store.bot(side)?.ok_or_else(|| anyhow!("unknown bot"))?.config;
    let up = of_side(hub, page, side);
    // interface-text-ok: the agent reads it
    let one = "a decision is already waiting: ask one question at a time; its answer comes to you in a turn here";
    ensure!(!up.iter().any(|card| card.created_at >= started_at), one);
    let question = hub.rounds.question_of(chat);
    let before: Vec<Entry> =
        up.into_iter().filter(|card| card.data[ASKED_FOR].as_str() == question.as_deref()).collect();
    // Its words may repeat whatever the turn read.
    let held = Heard::on(hub, page, side).level();
    if held.is_ceiling() {
        level::stamp(&mut data, held);
    }
    data["author"] = side.into();
    data["asker"] = json!(Asker::Tool);
    data[PAGE] = json!({"id": page, "side": side});
    if let Some(question) = question {
        data[ASKED_FOR] = question.into();
    }
    let mut copy = decision::pressed_only(data.clone());
    copy["author"] = me.owner().into();
    // What the user types in that chat is for the bot there.
    copy["ownWords"] = false.into();
    // Whom that chat's bot talks with there: of its thread's own card, the thread.
    let own_thread = talk.members.iter().any(|member| member != side && member == me.owner());
    let with = if own_thread {
        conversation::named_side(&hub.store, page, side)
    } else {
        conversation::other_side(hub, &talk, &me)
    };
    copy[PAGE]["name"] = with.unwrap_or_else(|| talk.name.clone()).into();
    let copied = !conversation::is_group(&talk);
    let id = {
        let pages = hub.rounds.locked();
        super::settle::still_open(hub, &pages, chat)?;
        hub.change_rounds(|c| {
            for card in &before {
                change(c, card, |data| decision::mark_expired(data, Expiry::AskedAgain.text()))?;
            }
            let id = c.add(&Lane::main(page), EntryKind::Notice, c.max_turn(page)?, &data)?;
            if !copied {
                return Ok(id);
            }
            copy[PAGE]["card"] = id.as_str().into();
            let shown = c.add(&Lane::main(me.owner()), EntryKind::Notice, c.max_turn(me.owner())?, &copy)?;
            c.edit(&id, |data| {
                data[COPY] = shown.into();
                true
            })?;
            Ok(id)
        })?
    };
    for _ in &before {
        Expiry::AskedAgain.capture(hub);
    }
    // A look at a stuck turn that asks the user did something about it.
    watch::acted(hub, chat);
    hub.store.entry(&id).ok_or_else(|| anyhow!("couldn't save the card"))
}

/// The call that put card `id` up was gone before it heard so: the card comes down again.
pub fn take_down(hub: &Hub, id: &str) {
    let _pages = hub.rounds.locked();
    let Ok(card) = decision::pending_card(&hub.store, id) else { return };
    let why = Expiry::Cancelled;
    match hub.change_rounds(|c| change(c, &card, |data| decision::mark_expired(data, why.text()))) {
        Ok(()) => why.capture(hub),
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't take a page's card down"),
    }
}

/// What a Stop on a page ends of its cards: those that wait, and those whose answer nobody read yet.
pub(super) struct Stopped(Vec<Entry>);

/// What a Stop on `page`, whose sides had `due` to come, ends of its cards.
pub(super) fn stopped(hub: &Hub, page: &str, due: &VecDeque<Due>) -> Stopped {
    let unread = due.iter().filter(|due| due.left.is_none()).filter_map(|due| match &due.why {
        Cause::Choice(answer) => answered_by(hub, &due.side, &hub.store.entry(answer)?),
        _ => None,
    });
    let unread: Vec<Entry> = unread.collect();
    Stopped(waiting_on(hub, page).into_iter().chain(unread).collect())
}

impl Stopped {
    pub(super) fn write(&self, c: &mut Change<'_>) -> Result<()> {
        for card in &self.0 {
            change(c, card, |data| {
                decision::take_answer_off(data);
                decision::mark_expired(data, Expiry::Stopped.text());
            })?;
        }
        Ok(())
    }

    pub(super) fn count(&self, hub: &Hub) {
        for _ in &self.0 {
            Expiry::Stopped.capture(hub);
        }
    }
}

/// The user pressed `option` on `card`, or on its copy: their choice is on the page, and that side has a turn coming that
/// reads it.
pub fn choose(hub: &Hub, card: Entry, option: &str) -> Result<Value> {
    let card = itself(hub, card)?;
    let (page, side) = place(&card.data).ok_or_else(|| anyhow!("not a page's card"))?;
    ensure!(chats::member_of(hub, page, side), "whoever asked is no longer in the conversation");
    let (choice, via) =
        decision::answer_card(&card, option, false).ok_or_else(|| anyhow!("no such option on that card"))?;
    let mut data = json!({
        "text": choice, "from": "decision", "decisionId": card.id, "decisionChoice": choice, "status": "sent",
        "replyTo": quote(&card),
    });
    let level = group::held_at(&card);
    if level.is_ceiling() {
        level::stamp(&mut data, level);
    }
    let shown = card.data[COPY].as_str().and_then(|copy| hub.store.entry(copy));
    let mut pages = hub.rounds.locked();
    // Another press may have come first.
    decision::pending_card(&hub.store, &card.id)?;
    let waits = !pages.page(page).speaking.is_empty();
    let (round, opened, answer) = hub.change_rounds(|c| {
        let (round, opened) = c.join(page, USER, &Levels::of_others(level))?;
        let answer = c.add(&Lane::main(page), EntryKind::User, c.max_turn(page)? + 1, &data)?;
        // What the user chose shows under the copy too.
        if let Some(copy) = &shown {
            c.add(&Lane::main(&copy.bot_id), EntryKind::User, copy.turn, &data)?;
        }
        answered(c, &card, (page, side), round.n, &answer, &choice, waits)?;
        Ok((round, opened, answer))
    })?;
    pages.page(page).add(due(&card, side, answer));
    go(hub, &mut pages, page);
    drop(pages);
    via.capture(hub, "group");
    if opened {
        opened_by(hub, &round, Cause::Choice(String::new()).word());
    }
    Ok(json!({"choice": choice}))
}

/// The turn of `side` that reads `answer` to `card`, for what the card was set for.
fn due(card: &Entry, side: &str, answer: String) -> Due {
    Due::new(side, Cause::Choice(answer), card.data[ASKED_FOR].as_str().map(str::to_owned))
}

fn quote(card: &Entry) -> Value {
    let author = card.data["author"].as_str().unwrap_or_default();
    crate::chat::replies::quote_of(&card.id, author, card.data["question"].as_str().unwrap_or_default())
}

/// `card` has its answer, message `answer`, which its side has still to read. `waits`: a turn runs there now, which comes
/// first.
fn answered(
    c: &mut Change<'_>,
    card: &Entry,
    (page, side): (&str, &str),
    round: i64,
    answer: &str,
    choice: &str,
    waits: bool,
) -> Result<()> {
    change(c, card, |data| {
        decision::mark_answered(data, choice);
        if waits {
            decision::set_answer_waits(data, Some(AnswerWait::OtherTurn));
        }
    })?;
    c.side(page, round, side, |_, state| state.chosen.push(answer.to_owned()))
}

/// The user's message `words`, in round `round` of `page`, is for `side`: it answers the newest card that side has up
/// there, whatever it says (`decisions::message_answer`). It quotes that card, unless others are `beside` that side, whose
/// cards it may answer too. The turn that reads it; none when it answers no card. Under the pages' lock.
pub(super) fn typed(
    hub: &Hub,
    (page, round): (&str, i64),
    (side, beside): (&str, bool),
    words: &Entry,
    waits: bool,
) -> Option<Due> {
    let card = of_side(hub, page, side).pop()?;
    let (choice, via) = message_answer(&card, words)?;
    let saved = hub.change_rounds(|c| {
        c.edit(&words.id, |data| {
            data["decisionId"] = card.id.as_str().into();
            data["decisionChoice"] = choice.as_str().into();
            data[ANSWERS][side] = card.id.as_str().into();
            if data["replyTo"].is_null() && !beside {
                data["replyTo"] = quote(&card);
            }
            true
        })?;
        answered(c, &card, (page, side), round, &words.id, &choice, waits)
    });
    if let Err(error) = saved {
        // The words are read all the same, and the card still waits.
        crate::analytics::errors::host_error!(hub, "couldn't answer a card with what was written", error: &error, page);
        return None;
    }
    via.capture(hub, "group");
    Some(due(&card, side, words.id.clone()))
}

/// The card of `side`'s that `answer` answers.
fn answered_by(hub: &Hub, side: &str, answer: &Entry) -> Option<Entry> {
    match answer.data[ANSWERS][side].as_str() {
        Some(card) => decision::answered_card(&hub.store, &json!({"decisionId": card})),
        None => decision::answered_card(&hub.store, &answer.data),
    }
}

/// `side` has yet to read `answer`, which the last host left in `round`: it has its turn.
pub(super) fn left(hub: &Hub, round: &Round, side: &str, answer: &str) {
    let Some(card) = hub.store.entry(answer).and_then(|answer| answered_by(hub, side, &answer)) else { return };
    let reads = due(&card, side, answer.to_owned());
    let reads = match round.panel(answer) {
        Some(panel) => Due::for_user(side, panel).reading(reads),
        None => reads,
    };
    hub.rounds.locked().page(&round.page).add(reads);
}

/// What a turn that reads `answer` is told, and what holds it: the card's own words. None when that is gone.
pub(super) fn told(hub: &Hub, me: &BotConfig, answer: &str) -> Option<(String, Levels)> {
    let answer = hub.store.entry(answer)?;
    let card = answered_by(hub, &me.id, &answer)?;
    let prompt = crate::agent::bot::answer_prompt(hub, me, &card, &answer);
    Some((prompt, Levels::of_others(group::held_at(&card))))
}

/// The turn of `side` that was to read `answer` never began, as the page says: nothing waits for it any more. The side's
/// next turn there has it among what was said.
pub(super) fn unread(hub: &Hub, page: &str, side: &str, answer: &str) {
    let saved = hub.change_rounds(|c| {
        let Some(round) = c.open_round(page)?.filter(|round| !round.side(side).chosen.is_empty()) else {
            return Ok(());
        };
        c.side(page, round.n, side, |_, state| state.chosen.retain(|unread| unread != answer))
    });
    if let Err(error) = saved {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't let go of a choice nobody read");
    }
    waits_no_more(hub, side, answer);
}

/// The turn that reads `answer` began: its card says no longer that it waits.
pub(super) fn read(hub: &Hub, side: &str, answer: &str) {
    let Some((why, since)) = waits_no_more(hub, side, answer) else { return };
    let agent = hub.store.bot(side).ok().flatten().map(|row| row.config.backend).unwrap_or_default();
    analytics::decision_answer_waited(hub, &agent, "group", why, (now_ms() - since) / 1000);
}

/// Takes off `side`'s card that `answer` answers, and off its copy, that the answer waits: why it did, and since when.
fn waits_no_more(hub: &Hub, side: &str, answer: &str) -> Option<(AnswerWait, i64)> {
    let answer = hub.store.entry(answer)?;
    let card = answered_by(hub, side, &answer)?;
    let why = AnswerWait::deserialize(&card.data[ANSWER_WAITS]).ok()?;
    let saved = hub.change_rounds(|c| change(c, &card, |data| decision::set_answer_waits(data, None)));
    if let Err(error) = saved {
        tracing::warn!(error = format!("{error:#}"), "couldn't note that a choice waits no more");
    }
    Some((why, answer.created_at))
}
