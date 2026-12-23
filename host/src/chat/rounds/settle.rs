//! A round's end: nobody has a turn left to take ([`settle`]), or the user stopped it ([`stop`]). What each side handed
//! on during it ([`submit`]) goes to its home then, its record keeps all of it, and its forks end: the next round starts
//! new ones.

use super::ask::{self, End};
use super::turn;
use super::{Pages, Why};
use crate::access::Level;
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::group::{self, chats};
use crate::chat::team::conclusion::{self, Handed};
use crate::chat::team::{conversation, limit};
use crate::chat::work;
use crate::hub::Hub;
use crate::remote::push::AlertSource;
use crate::store::rounds::{Change, Concluded, Question, Reason, Round, RoundState, Said};
use crate::store::{BotConfig, now_ms};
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
        close(hub, round, RoundState::Settled, |_| Ok(()))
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
    (on || from) && pages.live(open, question) || from && !question.waits() && !question.heard
}

/// A round that just closed.
struct Closed {
    talk: BotConfig,
    round: Round,
    handed: Vec<Handed>,
}

/// Writes that `round` is over: its record, with what its sides handed on, and what waits for their homes, in one write
/// with `also`. Under the pages' lock.
fn close(
    hub: &Hub,
    mut round: Round,
    how: RoundState,
    also: impl FnOnce(&mut Change<'_>) -> Result<()>,
) -> Option<Closed> {
    let talk = conversation::get(&hub.store, &round.page)?;
    let mut sides: Vec<_> = round.sides.iter().collect();
    // Its card has them, and its topic comes, in the order the page names its sides in, not in that of their ids.
    sides.sort_by_key(|(side, _)| talk.members.iter().position(|member| member == *side));
    let handed: Vec<Handed> =
        sides.into_iter().filter_map(|(side, state)| conclusion::handed(hub, &talk, side, state, round.n)).collect();
    round.state = how;
    round.settled_at = Some(now_ms());
    round.topic = handed.iter().find_map(|h| h.conclusion.topic.clone());
    round.conclusions = handed
        .iter()
        .filter(|h| h.by_fork)
        .map(|h| Concluded { by: h.home.clone(), text: h.conclusion.text.clone(), level: h.conclusion.level })
        .collect();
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
            "kind": conversation::kind(hub, &talk), "level": round.level.word(), "turns": turns,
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
/// is over, with what its sides had handed on. Work handed out there goes on; what comes back opens a round.
pub fn stop(hub: &Hub, page: &str) {
    let Some(talk) = conversation::get(&hub.store, page) else { return };
    let (due, ended, closed) = {
        let mut pages = hub.rounds.locked();
        let due = pages.all.get_mut(page).map(|page| {
            page.reply = None;
            page.busy.clear();
            std::mem::take(&mut page.due)
        });
        let open = hub.store.open_questions().unwrap_or_else(|error| {
            tracing::warn!(page, error = format!("{error:#}"), "couldn't read what waits on a stopped page");
            Vec::new()
        });
        let (mut ended, unheard): (Vec<Question>, Vec<Question>) = open
            .into_iter()
            .filter(|q| {
                let from = q.from.as_ref().is_some_and(|from| from.page == page);
                if q.waits() { q.page == page } else { from }
            })
            .partition(Question::waits);
        let ends: Vec<_> = ended
            .iter()
            .map(|q| {
                let end = End::cut(q, Reason::Stopped);
                let line = end.line(hub, q);
                (end, line)
            })
            .collect();
        let write = |c: &mut Change<'_>| {
            for (question, (end, line)) in ended.iter_mut().zip(&ends) {
                ask::finish(c, question, end, line.as_ref())?;
            }
            for mut question in unheard {
                ask::hear(&mut question);
                c.save(&question)?;
            }
            Ok(())
        };
        let closed = if let Ok(Some(round)) = hub.store.open_round(page) {
            close(hub, round, RoundState::Stopped, write)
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
    for due in due {
        match &due.why {
            Why::Reports(tasks) => turn::reports_home(hub, page, &due.side, tasks),
            Why::FollowUp(id) => hub.routines.drop_group_follow_up(hub, id),
            Why::User | Why::Question | Why::Answers | Why::Background => {}
        }
    }
    if let Some(closed) = closed {
        closed.go_home(hub);
    }
}

/// The page is deleted: its rounds go with it.
pub fn forget(hub: &Hub, page: &str) {
    let mut pages = hub.rounds.locked();
    pages.all.remove(page);
    if let Err(error) = hub.change_rounds(|c| c.forget(page)) {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't delete a page's rounds");
    }
}

/// The running turn of `chat`, a side's fork, hands `text` to its home (`report_conclusion`), which hears all it was
/// handed once the round is over. The same words again add nothing.
pub fn submit(hub: &Hub, chat: &str, text: String, topic: Option<String>) -> Result<()> {
    let (page, side) = chats::place(chat).ok_or_else(|| anyhow!("requires a conversation side"))?;
    let talk = conversation::get(&hub.store, page).ok_or_else(|| anyhow!("not a conversation"))?;
    ensure!(talk.members.iter().any(|m| m == side) && !conversation::closed_to(hub, &talk, side), "not a participant");
    let said = Said { text, topic, level: Level::of(hub.ceilings.access(chat)), hops: limit::hops(hub, chat) };
    let pages = hub.rounds.locked();
    let speaks = pages.all.get(page).is_some_and(|page| page.speaking.iter().any(|s| s.side == side));
    ensure!(speaks && hub.runtime(chat).turn_runs(), "no active conversation turn");
    hub.change_rounds(|c| {
        let round = c.open_round(page)?.ok_or_else(|| anyhow!("this round is over"))?;
        c.side(page, round.n, side, |round, side| {
            let handed = &mut round.sides.entry(side.to_owned()).or_default().said;
            if handed.iter().all(|earlier| earlier.text != said.text) {
                handed.push(said);
            }
        })?;
        Ok(())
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
