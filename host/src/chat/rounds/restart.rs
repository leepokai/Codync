//! What the last host left of the rounds, taken up as this one starts ([`restore`]). A turn its agent's shim ran on with
//! is taken over by its fork's actor first (`turn::taken_over`); one that was cut off goes on once in its session, told
//! of the restart. What hadn't started is asked again, what nobody read (an answer, or that only work is left) goes to
//! whoever asked, and the user's words nobody read get their turn. Whatever then has nothing left to come ends, so
//! nobody waits for good: the same look ([`sweep`]) runs with the watchdog's.

use super::ask::{self, End};
use super::{Coming, Due, Left, cards, go, panel, settle, turn, watch};
use crate::analytics::errors::host_error;
use crate::chat::group::{self, chats};
use crate::chat::team::{conclusion, conversation};
use crate::chat::work;
use crate::hub::Hub;
use crate::store::rounds::{Back, Cause, Look, Question, Reason, Round, Running, Stands, Via};
use crate::store::{INTERRUPTED, Lane};
use anyhow::{Result, anyhow};
use std::collections::HashSet;
use std::sync::Arc;

/// Why a question the last host left waiting can't be asked again.
const RECIPIENT_GONE: &str = "The recipient was deleted or hidden before it could answer.";

/// Why a question isn't asked again once the user closed messages between this computer's bots.
const CLOSED: &str = "The user closed messages between this computer's bots before it was sent.";

/// Why a question ends that nothing runs for any more.
const LOST: &str = "It ended without an answer, and nothing runs for it any more. Partial work may have happened.";

/// Takes up every round the last host left, once the bots' actors and boxes run and each fork whose agent was left
/// mid-turn has it again, or let it go.
pub async fn restore(hub: &Arc<Hub>) {
    hub.adoptions.sides_settled().await;
    if let Err(error) = take_up(hub) {
        host_error!(hub, "couldn't read the rounds left open", error: &error);
    }
    {
        let mut pages = hub.rounds.locked();
        pages.held = false;
        let due: Vec<String> = pages.all.keys().cloned().collect();
        for id in &due {
            go(hub, &mut pages, id);
        }
    }
    sweep(hub);
}

pub(super) fn take_up(hub: &Arc<Hub>) -> Result<()> {
    let (rounds, open) = (hub.store.open_rounds()?, hub.store.open_questions()?);
    for question in &open {
        crate::chat::team::assistant::relist(hub, question);
    }
    for round in &rounds {
        for (side, state) in &round.sides {
            if let Some(running) = &state.turn {
                goes_on(hub, round, side, running);
            }
            let reads =
                |answer: &&String| state.turn.as_ref().is_none_or(|t| t.why != Cause::Choice((*answer).clone()));
            for answer in state.chosen.iter().filter(reads) {
                cards::left(hub, round, side, answer);
            }
            for stuck in watch::left(round, state) {
                hub.rounds.locked().page(&round.page).add(Due::new(side, Cause::Watchdog(stuck), None));
            }
        }
        unread_words(hub, &round.page)?;
    }
    let (unasked, begun): (Vec<_>, Vec<_>) = open.iter().partition(|q| q.waits() && !q.begun);
    for question in unasked {
        ask_again(hub, question);
    }
    // Whoever asked hears once nobody has a turn left for any of it, which is known by now.
    for question in begun {
        let news = if question.waits() {
            // That only work is left, where the turn that was to hear so never began.
            question.under_way.as_ref().is_some_and(|so_far| !so_far.told)
        } else {
            !matches!(question.back, Back::Computer { .. } | Back::Group { .. })
        };
        if news {
            ask::tell(hub, question);
        }
    }
    Ok(())
}

/// `side`'s turn in `round`, which the last host left `running`: taken over with its agent, cut off once and going on,
/// or over.
fn goes_on(hub: &Hub, round: &Round, side: &str, running: &Running) {
    // The last host may have stopped before it took that one off its list.
    if let Cause::FollowUp(id) = &running.why {
        hub.routines.follow_up_began(hub, id);
    }
    let chat = chats::id(&round.page, side);
    let session = hub.store.bot(&chat).ok().flatten().is_some_and(|row| !row.deleted && row.session_id.is_some());
    {
        let mut pages = hub.rounds.locked();
        let page = pages.page(&round.page);
        if page.due.iter().any(|due| due.side == side && matches!(due.left, Some(Left::Running(..)))) {
            return;
        }
        page.has_read(side, &running.why);
        // One on another computer goes on there, however often this one restarts.
        if session && !running.cut || is_elsewhere(hub, &round.page, side) {
            // What came in while it ran waits for it.
            let mut due = Due::again(side, running, round);
            due.apart = due.apart.or_else(|| asked_beside(hub, round, running));
            page.due.push_front(Due { left: Some(Left::CutOff), ..due });
            return;
        }
        let over = hub.change_rounds(|c| {
            c.side(&round.page, round.n, side, |_, state| {
                state.turn = None;
                if let Some(which) = running.why.looks() {
                    state.looked(which, &Look::Failed(Some(INTERRUPTED.to_owned())));
                    state.looks_rest(Some(which), false, false);
                }
            })
        });
        if let Err(error) = over {
            tracing::warn!(chat, error = format!("{error:#}"), "couldn't end a turn a restart cut off");
        }
    }
    // What it had handed on stands for the reports it read, as at any turn's end.
    if running.question.is_none() && round.side(side).handed_on {
        work::reported(hub, side, &work::unread(&hub.store, side, running.why.reports()));
    }
    if turn::is_for_user(&running.why, running.question.is_some()) {
        // No question of theirs says so.
        group::couldnt_answer(hub, &Lane::main(&round.page), &hub.bot_name(side), &anyhow!(INTERRUPTED));
    }
    let end = End::failed(Reason::Restart, INTERRUPTED);
    turn::comes_to_nothing(hub, &round.page, side, &running.why, running.question.as_deref(), true, &end);
    panel::never_went(hub, &round.page, side, &running.words, Stands::Failed);
}

/// Whether `side` of `page` is a bot of another computer.
fn is_elsewhere(hub: &Hub, page: &str, side: &str) -> bool {
    conversation::get(&hub.store, page).is_some_and(|page| page.remote(side).is_some())
}

/// The message that asked others too what `running` answers, who answer at the same time.
fn asked_beside(hub: &Hub, round: &Round, running: &Running) -> Option<String> {
    let question = running.question.as_ref().filter(|_| running.why == Cause::Question)?;
    let question = hub.store.question(question).ok().flatten().filter(|q| q.page == round.page)?;
    asks_others(hub, &question).then_some(question.entry)
}

/// Whether the message of `question` asked others too.
fn asks_others(hub: &Hub, question: &Question) -> bool {
    let asked = hub.store.questions_of(&question.page, question.round).unwrap_or_default();
    asked.iter().any(|q| q.entry == question.entry && q.id != question.id)
}

/// Whoever has still to answer one of the user's messages on `page` gets its turn, but for the turns that begin anew by
/// themselves ([`goes_on`], an answer to a card).
fn unread_words(hub: &Hub, page: &str) -> Result<()> {
    let mut pages = hub.rounds.locked();
    let Some(round) = hub.store.open_round(page)? else { return Ok(()) };
    for panel in &round.panels {
        for due in panel::due(panel) {
            let state = round.side(&due.side);
            let has_it = state.turn.as_ref().is_some_and(|running| running.words.contains(&panel.words));
            if !has_it && !state.chosen.contains(&panel.words) {
                pages.page(page).add(due);
            }
        }
    }
    Ok(())
}

/// `question` hadn't started: it is asked again, unless its recipient is gone or the user closed messages between the
/// two. One a letter carries waits for its network, which sends it as it comes up (`team::remote::left`), as what came
/// of a question from another computer does.
fn ask_again(hub: &Hub, question: &Question) {
    let end = |reason, why: &str| {
        ask::end(hub, &question.id, &End::failed(reason, why));
    };
    if question.letter.is_some() {
        ask::took(hub, &question.id, true);
        return;
    }
    let row = hub.store.bot(&question.recipient).ok().flatten();
    let in_group = || conversation::get(&hub.store, &question.page).is_some_and(|page| conversation::is_group(&page));
    let runs = row.is_some_and(|row| !row.deleted && (!row.config.hidden || in_group()))
        || is_elsewhere(hub, &question.page, &question.recipient);
    let there = runs && chats::member_of(hub, &question.page, &question.recipient);
    if !there {
        end(Reason::Gone, RECIPIENT_GONE);
    } else if is_closed(hub, question) {
        end(Reason::Closed, CLOSED);
    } else {
        let due = Due::asked(question, asks_others(hub, question));
        hub.rounds.locked().page(&question.page).add(due);
    }
}

/// Whether the user closed the way `question` was sent since: this computer's own row, which holds what its bots and
/// threads send each other. Not an outside app's thread, whichever side it is (`work::level::own_row`), nor what a bot
/// asks its own thread.
fn is_closed(hub: &Hub, question: &Question) -> bool {
    let of_app = |id: &str| {
        let row = hub.store.bot(id).ok().flatten();
        row.is_some_and(|row| work::external::of_thread(&hub.store, &row.config).is_some())
    };
    let asked_by_app = match &question.back {
        Back::Computer { .. } | Back::Mailbox { .. } | Back::Group { .. } => return false,
        Back::Home { home, .. } => of_app(home),
    };
    question.via != Via::OwnThread
        && !asked_by_app
        && !of_app(&question.recipient)
        && !crate::access::local_level(&hub.store).sends()
}

/// Ends the questions nothing is left to come for (no turn, nothing asked or handed out for them, no letter on its way)
/// and closes the rounds nobody has a turn left in. After a start, none should be there (`question_ended` with `lost`).
pub fn sweep(hub: &Hub) {
    crate::chat::team::remote::look(hub);
    conclusion::again(hub);
    let open = ask::open_questions(hub);
    let lost: Vec<String> = {
        let pages = hub.rounds.locked();
        if pages.held {
            return;
        }
        let left = |q: &Question| q.letter.is_some() || pages.coming(hub, &open, q, &[]) != Coming::Nothing;
        open.iter().filter(|q| q.waits() && !left(q)).map(|q| q.id.clone()).collect()
    };
    for id in lost {
        tracing::warn!("a question waited with nothing left to come for it");
        ask::end(hub, &id, &End::failed(Reason::Lost, LOST));
    }
    for round in hub.store.open_rounds().unwrap_or_default() {
        // A look the last host left at its end, or that was cut off for good, while another turn keeps the round open.
        for side in round.sides.keys() {
            watch::over(hub, &round.page, side);
        }
        settle::settle(hub, &round.page);
    }
}

/// The tasks whose threads wait for an answer: they keep their session for it (`work::restore`) rather than start their
/// work over.
pub fn waited_for(hub: &Hub) -> HashSet<String> {
    let threads =
        hub.store.homes_with_news().unwrap_or_default().into_iter().filter(|home| conclusion::brings(hub, home));
    let waiting = ask::waiting(hub).into_keys().chain(threads);
    waiting.filter_map(|thread| work::task_id_of(&hub.store, &thread)).collect()
}
