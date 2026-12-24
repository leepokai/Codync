//! A round's end: nobody has a turn left to take ([`settle`]), or the user stopped it ([`stop`]). What each side handed
//! on during it ([`submit`]) goes to its home then, its record keeps all of it, and its forks end: the next round starts
//! new ones.

use super::ask::{self, End, Heard};
use super::turn;
use super::{Left, Pages, opened_by};
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::group::{self, chats};
use crate::chat::team::conclusion::{self, Handed};
use crate::chat::team::{conversation, limit};
use crate::chat::work;
use crate::hub::Hub;
use crate::remote::push::AlertSource;
use crate::store::BotConfig;
use crate::store::rounds::{Cause, Change, ForHome, Levels, Question, Reason, Round, RoundState, Said, USER};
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
    handed: Vec<Handed>,
}

/// Writes that `round` is over: its record, with what its sides handed on, and what waits for their homes, in one write
/// with `also`. `open`: the questions whose answers may still bring a home more. Under the pages' lock.
fn close(
    hub: &Hub,
    mut round: Round,
    how: RoundState,
    open: &[Question],
    also: impl FnOnce(&mut Change<'_>) -> Result<()>,
) -> Option<Closed> {
    let talk = conversation::get(&hub.store, &round.page)?;
    let mut sides: Vec<_> = round.sides.iter_mut().collect();
    // Its card has them, and its topic comes, in the order the page names its sides in, not in that of their ids.
    sides.sort_by_key(|(side, _)| talk.members.iter().position(|member| member == *side));
    let mut handed: Vec<Handed> = Vec::new();
    for (side, state) in sides {
        handed.extend(conclusion::handed(hub, &talk, side, state, round.n, open));
    }
    round.state = how;
    round.topic = handed.iter().find_map(|h| h.conclusion.topic.clone());
    round.conclusions = handed.iter().filter_map(Handed::on_record).collect();
    let saved = hub.change_rounds(|c| {
        also(c)?;
        for handed in &handed {
            handed.keep(c)?;
        }
        c.save_round(&round)
    });
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't close a round", error: &error, page = round.page);
        return None;
    }
    Some(Closed { talk, round, handed })
}

impl Closed {
    /// Its conclusions go to the homes they wait for, and its forks end. Without the pages' lock: a thread's home takes
    /// its box's.
    fn go_home(self, hub: &Hub) {
        let Self { talk, round, handed } = self;
        let turns: u32 = round.sides.values().map(|side| side.turns).sum();
        let submissions: usize = round.sides.values().map(|side| side.said.len()).sum();
        let properties = json!({
            "kind": conversation::kind(hub, &talk), "level": round.level().word(), "turns": turns,
            "how": round.state.word(), "topic": round.topic.is_some(), "conclusions": round.conclusions.len(),
            // How often a fork handed something on, all of it one conclusion of its side.
            "submissions": submissions,
            // What a home hears as it came, since its fork handed on nothing.
            "originals": handed.len() - round.conclusions.len(),
        });
        analytics::capture(hub, Event::RoundSettled, properties.as_object().cloned().unwrap_or_default());
        for side in round.sides.iter().filter(|(_, state)| state.turns > 0).map(|(side, _)| side) {
            // None runs: a host that just started took none up.
            let _ = hub.send_cmd(&chats::id(&talk.id, side), Cmd::RoundOver(round.n));
        }
        if round.topic.is_some() {
            hub.emit_bot(&talk.id);
        }
        for handed in handed {
            handed.go_home(hub);
        }
    }
}

/// Stop on `page`: the turns there end, what waits there fails with "stopped" and whoever asked hears so, and its round
/// is over, with what its sides had handed on. Work handed out there goes on; what comes back opens a round. An answer
/// to something asked from there stays where it is given.
pub fn stop(hub: &Hub, page: &str) {
    let Some(talk) = conversation::get(&hub.store, page) else { return };
    let (due, ended, closed) = {
        let mut pages = hub.rounds.locked();
        let due = pages.all.get_mut(page).map(|page| {
            page.reply = None;
            page.busy.clear();
            std::mem::take(&mut page.due)
        });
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
        (due.unwrap_or_default(), ended, closed)
    };
    for member in &talk.members {
        let _ = hub.send_cmd(&chats::id(page, member), Cmd::CancelGroup { chat: page.to_owned() });
    }
    for question in ended.iter().filter(|q| !q.waits()) {
        ask::over(hub, question);
    }
    // One the last host left runs already: what it was for is settled as it ends (`turn::ended`).
    for due in due.iter().filter(|due| !matches!(due.left, Some(Left::Running(..)))) {
        turn::let_go(hub, page, &due.side, &due.why, due.question.as_deref(), false);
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
const STOPPED: &str = "the user stopped this conversation: nothing goes on from it any more";

/// Refuses what the running turn of `chat` sends to others once a Stop closed the round it is in, where `chat` is a
/// side's for a page.
pub(crate) fn check_open(hub: &Hub, chat: &str) -> Result<()> {
    let Some((page, side)) = chats::place(chat) else { return Ok(()) };
    let Some(of) = hub.rounds.locked().round_of(page, side) else { return Ok(()) };
    ensure!(hub.store.open_round(page)?.is_some_and(|round| round.n == of), STOPPED);
    Ok(())
}

/// The running turn of `chat`, a side's fork, hands `text` to its home (`report_conclusion`), which hears all it was
/// handed once the round is over. The same words again add nothing.
pub fn submit(hub: &Hub, chat: &str, text: String, topic: Option<String>) -> Result<()> {
    let (page, side) = chats::place(chat).ok_or_else(|| anyhow!("requires a conversation side"))?;
    let talk = conversation::get(&hub.store, page).ok_or_else(|| anyhow!("not a conversation"))?;
    ensure!(talk.members.iter().any(|m| m == side) && !conversation::closed_to(hub, &talk, side), "not a participant");
    let stamp = Heard::on(hub, page, side).level();
    let said = Said { text, topic, level: hub.ceilings.access(chat), stamp, hops: limit::hops(hub, chat) };
    let pages = hub.rounds.locked();
    let of = pages.round_of(page, side).filter(|_| hub.runtime(chat).turn_runs());
    let of = of.ok_or_else(|| anyhow!("no active conversation turn"))?;
    hub.change_rounds(|c| {
        // Whatever opened since a Stop closed its own.
        ensure!(c.open_round(page)?.is_some_and(|round| round.n == of), STOPPED);
        c.side(page, of, side, |_, state| {
            if state.said.iter().all(|earlier| earlier.text != said.text) {
                state.said.push(said);
            }
        })
    })
}

/// The push for `side`'s answer `text` to the user's words on `page`.
pub(super) fn alert(hub: &Hub, page: &str, side: &str, text: &str) {
    let Ok(Some(side)) = hub.store.bot(side) else { return };
    let name = work::side_name(&hub.store, &side.config);
    if let Err(error) = group::alert(hub, page, (&side.config.id, &name), text, AlertSource::Reply) {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't alert an answer");
    }
}
