//! What a side hands its home while a round is open ([`submit`]), and the round's end: nobody has a turn left to take
//! ([`settle`]), or the user stopped it ([`stop`]). What a home is owed that its fork handed on nothing of goes to it
//! then as it came, the round's record stays, and its forks end: the next round starts new ones.

use super::ask::{self, End, Heard};
use super::{Pages, opened_by};
use super::{away, cards, turn, watch};
use crate::access::{Level, stricter};
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::group::{self, chats};
use crate::chat::team::conclusion;
use crate::chat::team::{conversation, limit};
use crate::chat::work;
use crate::hub::Hub;
use crate::remote::push::AlertSource;
use crate::store::BotConfig;
use crate::store::rounds::records::How;
use crate::store::rounds::{
    Cause, Change, Concluded, ForHome, Levels, Question, Reason, Round, RoundState, Said, USER,
};
use crate::store::{EntryKind, Lane};
use anyhow::{Result, anyhow, ensure};
use serde_json::json;

/// Closes `page`'s round when nobody has a turn left to take: none due or under way there, and none for a question asked
/// on it or from it. Work under way and a computer that is away have none to take, so they hold no round.
pub(super) fn settle(hub: &Hub, page: &str) {
    if hub.routines.stopping() {
        return;
    }
    let closed = {
        let mut pages = hub.rounds.locked();
        if pages.held || pages.all.get(page).is_some_and(|page| !page.quiet()) {
            return;
        }
        let read = hub.store.open_round(page).and_then(|round| Ok((round, hub.store.open_questions()?)));
        let (round, open) = match read {
            Ok((Some(round), open)) => (round, open),
            Ok((None, _)) => {
                pages.all.remove(page);
                return;
            }
            Err(error) => {
                tracing::warn!(page, error = format!("{error:#}"), "couldn't look at a round");
                return;
            }
        };
        if open.iter().any(|question| holds(&pages, &open, &round, question)) {
            return;
        }
        pages.all.remove(page);
        close(hub, round, RoundState::Settled, &open, |_| Ok(()))
    };
    if let Some(closed) = closed {
        closed.go_home(hub);
    }
}

/// Whether `question` keeps `round` open: somebody still has a turn to take for it, or its answer is on its way back
/// into the round.
fn holds(pages: &Pages, open: &[Question], round: &Round, question: &Question) -> bool {
    let on = question.page == round.page && question.round == round.n;
    let from = question.from.as_ref().is_some_and(|from| from.page == round.page && from.round == round.n);
    (on || from) && pages.live(open, question) || from && question.returns()
}

/// A round that just closed.
struct Closed {
    talk: BotConfig,
    round: Round,
    /// What goes to a home as it came.
    originals: Vec<conclusion::Coming>,
}

/// Writes that `round` is over, and what its sides' homes are owed that their forks handed on nothing of, in one write
/// with `also`. `open`: the questions whose answers may still bring a home more. Under the pages' lock.
fn close(
    hub: &Hub,
    mut round: Round,
    how: RoundState,
    open: &[Question],
    also: impl FnOnce(&mut Change<'_>) -> Result<()>,
) -> Option<Closed> {
    let talk = conversation::get(&hub.store, &round.page)?;
    let mut originals = Vec::new();
    for (side, state) in &mut round.sides {
        for owed in state.goes_home(open) {
            let about = Some(owed.about).filter(|about| !about.is_empty());
            let of = conclusion::Of { round: owed.round, about, answers: owed.report.is_none() };
            let report = owed.report.as_ref();
            originals.extend(conclusion::coming(hub, &talk, side, of, How::Original, &owed.said, report));
        }
    }
    for (side, state) in &mut round.sides {
        let watches = std::mem::take(&mut state.watches);
        // One the user stopped says nothing more: the next look finds what is still stuck.
        if how != RoundState::Stopped {
            originals.extend(watch::unsaid(hub, &talk, side, (round.n, state.answers), watches));
        }
    }
    // All that a thread waited for here is on its way to it then, but what waits for what its fork asked on about it.
    let done: Vec<String> =
        round.sides.iter().filter(|(_, state)| state.owed.is_empty()).map(|(side, _)| side.clone()).collect();
    round.state = how;
    let saved = hub.change_rounds(|c| {
        also(c)?;
        for original in &originals {
            original.keep(c)?;
        }
        for side in &done {
            c.has_come(&round.page, side)?;
        }
        c.save_round(&round)
    });
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't close a round", error: &error, page = round.page);
        return None;
    }
    Some(Closed { talk, round, originals })
}

impl Closed {
    /// Its forks end, and the homes that something came to as it came are woken for it. Without the pages' lock: a
    /// thread's home takes its box's.
    fn go_home(self, hub: &Hub) {
        let Self { talk, round, originals } = self;
        let turns: u32 = round.sides.values().map(|side| side.turns).sum();
        let properties = json!({
            "kind": conversation::kind(hub, &talk), "level": round.level().word(), "turns": turns,
            "how": round.state.word(), "topic": round.topic.is_some(), "conclusions": round.conclusions.len(),
            // What a home hears as it came, since its fork handed on nothing.
            "originals": originals.len(),
        });
        analytics::capture(hub, Event::RoundSettled, properties.as_object().cloned().unwrap_or_default());
        for side in round.sides.iter().filter(|(_, state)| state.turns > 0).map(|(side, _)| side) {
            // None runs: a host that just started took none up.
            let _ = hub.send_cmd(&chats::id(&talk.id, side), Cmd::RoundOver(round.n));
        }
        for original in originals {
            conclusion::wake(hub, &original.home);
        }
    }
}

/// Stop on `page`: the turns there end, what waits there fails with "stopped" and whoever asked hears so, and its round
/// is over, with what its sides had handed on. Work handed out there goes on; what comes back opens a round. An answer
/// to something asked from there stays where it is given.
pub fn stop(hub: &Hub, page: &str) {
    let Some(talk) = conversation::get(&hub.store, page) else { return };
    let (due, ended, cards, closed) = {
        let mut pages = hub.rounds.locked();
        let due = pages.all.get_mut(page).map(|page| {
            page.reply = None;
            page.busy.clear();
            std::mem::take(&mut page.due)
        });
        let due = due.unwrap_or_default();
        let cards = cards::stopped(hub, page, &due);
        let waits_here = |q: &Question| q.waits() && q.page == page;
        // Not what a chat itself asked, whose fork here would have read the answer for it.
        let from_here =
            |q: &Question| q.for_home != ForHome::Asked && q.from.as_ref().is_some_and(|from| from.page == page);
        let (mut ended, elsewhere): (Vec<Question>, Vec<Question>) =
            ask::open_questions(hub).into_iter().filter(|q| waits_here(q) || from_here(q)).partition(waits_here);
        let ends: Vec<_> = ended
            .iter()
            .map(|q| {
                let end = End::cut(q, Reason::Stopped);
                let line = end.line(hub, q);
                (end, line)
            })
            .collect();
        // What was asked from here nobody reads any more, now or once it is answered.
        let write = |c: &mut Change<'_>| {
            cards.write(c)?;
            for (question, (end, line)) in ended.iter_mut().zip(&ends) {
                question.heard = from_here(question);
                ask::finish(c, question, end, line.as_ref())?;
            }
            for mut question in elsewhere {
                (question.heard, question.answer) = (true, None);
                c.save(&question)?;
            }
            Ok(())
        };
        let round = hub.store.open_round(page).ok().flatten().or_else(|| last_owes(hub, page));
        let closed = if let Some(round) = round {
            close(hub, round, RoundState::Stopped, &[], write)
        } else {
            if let Err(error) = hub.change_rounds(write) {
                tracing::warn!(page, error = format!("{error:#}"), "couldn't end what waits on a stopped page");
            }
            None
        };
        (due, ended, cards, closed)
    };
    cards.count(hub);
    away::stop(&hub.rounds.locked(), page, None);
    for member in &talk.members {
        let _ = hub.send_cmd(&chats::id(page, member), Cmd::CancelGroup);
    }
    for question in ended.iter().filter(|q| !q.waits()) {
        ask::stopped(hub, question);
    }
    // Also of one the last host left running: its turn finds nothing left to tell as it ends.
    for due in due {
        turn::let_go(hub, page, &due.side, &due.why, due.question.as_deref(), due.left.is_some());
    }
    for side in &talk.members {
        turn::home_with_answers(hub, page, side, None);
    }
    if let Some(closed) = closed {
        closed.go_home(hub);
    }
}

/// A round of `page` that has what the last one still owes a home, where it does.
fn last_owes(hub: &Hub, page: &str) -> Option<Round> {
    hub.store.newest_round(page).ok().flatten().filter(Round::owes)?;
    let (round, _) = hub.change_rounds(|c| c.join(page, USER, &Levels::default())).ok()?;
    opened_by(hub, &round, Cause::User.word());
    Some(round)
}

/// The page is deleted: its rounds go with it.
pub fn forget(hub: &Hub, page: &str) {
    let mut pages = hub.rounds.locked();
    pages.all.remove(page);
    if let Err(error) = hub.change_rounds(|c| c.forget(page)) {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't delete a page's rounds");
    }
}

/// What a turn hears that still says something to others as it winds down after a Stop.
pub(super) const STOPPED: &str = "the user stopped this conversation: nothing goes on from it any more";

/// Refuses what the running turn of `chat` sends to others once a Stop closed the round it is in, where `chat` is a
/// side's for a page.
pub(crate) fn check_open(hub: &Hub, chat: &str) -> Result<()> {
    still_open(hub, &hub.rounds.locked(), chat)
}

/// [`check_open`], for what is written under the pages' lock too, so no Stop comes in between.
pub(super) fn still_open(hub: &Hub, pages: &Pages, chat: &str) -> Result<()> {
    let Some((page, side)) = chats::place(chat) else { return Ok(()) };
    let Some(of) = pages.round_of(page, side) else { return Ok(()) };
    ensure!(hub.store.open_round(page)?.is_some_and(|round| round.n == of), STOPPED);
    Ok(())
}

/// What a fork hands its home in one go (`report_conclusion`).
pub struct Handing {
    pub text: String,
    pub topic: Option<String>,
    /// Its home reads it at once, not with its next turn. So does a thread that waits for it, and one that hears of a
    /// look at a stuck turn, whatever its fork says.
    pub now: bool,
}

/// The running turn of `chat`, a side's fork, hands its home something: it is on the page and in the round's record, and
/// goes home, in one write. The same words again add nothing, though they stand for what this turn read too, and may be
/// wanted at once now.
pub fn submit(hub: &Hub, chat: &str, handing: Handing) -> Result<()> {
    let (page, side) = chats::place(chat).ok_or_else(|| anyhow!("requires a conversation side"))?;
    let talk = conversation::get(&hub.store, page).ok_or_else(|| anyhow!("not a conversation"))?;
    ensure!(talk.members.iter().any(|m| m == side) && !conversation::closed_to(hub, &talk, side), "not a participant");
    let Handing { text, topic, now } = handing;
    let stamp = Heard::on(hub, page, side).level();
    let said = Said { text, topic, level: hub.ceilings.access(chat), stamp, hops: limit::hops(hub, chat) };
    let (now, of_look) = {
        let pages = hub.rounds.locked();
        let of = pages.round_of(page, side).filter(|_| hub.runtime(chat).turn_runs());
        let of = of.ok_or_else(|| anyhow!("no active conversation turn"))?;
        // Whatever opened since a Stop closed its own.
        let round = hub.store.open_round(page)?.filter(|round| round.n == of);
        let mut round = round.ok_or_else(|| anyhow!(STOPPED))?;
        let running = round.side(side).turn;
        let about = running.as_ref().and_then(|running| running.about.clone());
        let reads_report = running.is_some_and(|running| !running.why.reports().is_empty());
        let reported = round.side(side).reported.filter(|_| reads_report);
        let place = conclusion::Of { round: of, about, answers: round.side(side).answers };
        let mut coming = conclusion::coming(hub, &talk, side, place, How::Quiet, &said, reported.as_ref());
        let again = round.conclusions.iter().any(|earlier| earlier.by == side && earlier.text == said.text);
        // The card names what its home is held to, as the capsule and the record do.
        let held = stricter(stricter(conversation::level(hub, &talk, side), said.level), said.stamp);
        let shown = json!({
            "text": "", "style": "info", "conclusion": {
                "home": side, "to": conversation::named_side(&hub.store, page, side), "topic": said.topic,
                "text": said.text, "level": Level::of(held).word(),
            },
        });
        hub.change_rounds(|c| {
            let mut of_look = false;
            if let Some(state) = round.sides.get_mut(side) {
                state.hands_on(of);
                of_look = watch::told(state);
            }
            let now = c.has_come(page, side)? || of_look || now;
            if again {
                c.save_round(&round)?;
                coming.as_ref().filter(|_| now).map_or(Ok(()), |coming| coming.sooner(c))?;
                return Ok((now, of_look));
            }
            c.add(&Lane::main(page), EntryKind::Notice, c.max_turn(page)?, &shown)?;
            if let Some(topic) = &said.topic {
                c.keep(&[(conversation::topic_key(page), topic.clone())], &[], &[])?;
                round.topic = Some(topic.clone());
            }
            round.conclusions.push(Concluded { by: side.to_owned(), text: said.text.clone(), level: said.stamp });
            c.save_round(&round)?;
            if let Some(coming) = &mut coming {
                coming.news.how = if now { How::Now } else { How::Quiet };
                coming.keep(c)?;
            }
            Ok((now, of_look))
        })?
    };
    if said.topic.is_some() {
        hub.emit_bot(page);
    }
    if of_look {
        watch::looked(hub, watch::Outcome::Told);
    }
    if now {
        conclusion::wake(hub, side);
    }
    Ok(())
}

/// The last thing a side said on a page that the user hears of by a push.
pub(super) struct Reply {
    pub side: String,
    pub text: String,
    pub source: AlertSource,
}

/// Nobody has a turn left to take on `page` now: what was said last there is pushed.
pub(super) fn said_last(hub: &Hub, page: &str) {
    let reply = hub.rounds.locked().all.get_mut(page).and_then(|state| state.reply.take());
    if let Some(reply) = reply {
        alert(hub, page, &reply);
    }
}

/// The push for `reply` on `page`.
pub(super) fn alert(hub: &Hub, page: &str, reply: &Reply) {
    let name = match hub.store.bot(&reply.side) {
        Ok(Some(side)) => work::side_name(&hub.store, &side.config),
        // One of another computer.
        _ => hub.bot_name(&reply.side),
    };
    if let Err(error) = group::alert(hub, page, (&reply.side, &name), &reply.text, reply.source) {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't alert an answer");
    }
}
