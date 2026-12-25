//! A turn that looks stuck (`work::watch`), as the pages have it: the line that says so ([`flag`]), the look a side has at
//! it in its fork ([`watchdog`]), and what its home hears of that ([`unsaid`]): what the fork hands on, at once, else what
//! the look came to, unless it found nothing wrong.

use super::{Due, wake};
use crate::agent::bot::NoticeStyle;
use crate::analytics::{self, Event};
use crate::chat::group::chats;
use crate::chat::team::conclusion::{self, Coming};
use crate::chat::work;
use crate::hub::Hub;
use crate::store::rounds::records::{How, of_work};
use crate::store::rounds::{Cause, Levels, Look, Looks, Round, RoundState, Said, SideState, Stuck, StuckTurn, Unsaid};
use crate::store::{BotConfig, EntryKind, Lane};
use anyhow::Result;
use serde_json::json;

/// What a look came to, for its home (`watchdog_looked`'s `outcome`).
#[derive(Clone, Copy)]
pub(super) enum Outcome {
    /// Its fork handed its home something.
    Told,
    Fine,
    /// Its fork's last words, or that it acted, went home.
    Said,
    Acted,
    /// Nobody looked.
    Failed,
}

impl Outcome {
    const fn word(self) -> &'static str {
        match self {
            Self::Told => "told",
            Self::Fine => "fine",
            Self::Said => "said",
            Self::Acted => "acted",
            Self::Failed => "failed",
        }
    }
}

/// A fork's turn that runs now.
pub struct Speaks {
    pub page: String,
    pub side: String,
    pub question: Option<String>,
}

/// The turns that run now on every page.
pub fn speaking(hub: &Hub) -> Vec<Speaks> {
    let pages = hub.rounds.locked();
    let turns = pages.all.iter().flat_map(|(page, state)| state.speaking.iter().map(move |turn| (page, turn)));
    let handled = turns.filter(|(_, turn)| turn.handles.is_some());
    handled
        .map(|(page, turn)| Speaks { page: page.clone(), side: turn.side.clone(), question: turn.question.clone() })
        .collect()
}

/// `page` says `line`, that a turn looks stuck.
pub fn flag(hub: &Hub, page: &str, line: &str) {
    let turn = hub.store.max_turn(page);
    hub.add_entry(&Lane::main(page), EntryKind::Notice, turn, &json!({"text": line, "style": NoticeStyle::Info}));
}

/// Whether `side` has a look at `turn` coming, or under way, on `page`.
pub fn is_watched(hub: &Hub, page: &str, side: &str, turn: &StuckTurn) -> bool {
    let round = hub.store.open_round(page).ok().flatten();
    round.is_some_and(|round| round.side(side).watches.iter().any(|watch| watch.stuck.turn == *turn))
}

/// `side`'s fork on `page` looks at `stuck`. False when it can't ([`wake`]).
pub fn watchdog(hub: &Hub, side: &str, page: &str, stuck: Stuck) -> bool {
    let levels = Levels::of_others(stuck.level);
    wake(hub, page, &levels, Due::new(side, Cause::Watchdog(stuck), None))
}

/// The turn that was to look at `turn` never ran, or found nothing left to look at (`None`).
pub(super) fn not_looked(hub: &Hub, page: &str, side: &str, turn: &StuckTurn, why: Option<&anyhow::Error>) {
    let _pages = hub.rounds.locked();
    let noted = hub.change_rounds(|c| {
        let Some(round) = c.open_round(page)? else { return Ok(()) };
        c.side(page, round.n, side, |_, state| match why {
            Some(why) => state.looked(Looks::At(turn), &Look::Failed(Some(format!("{why:#}")))),
            None => state.unwatch(turn),
        })
    });
    if let Err(error) = noted {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't note how a look at a stuck turn went");
    }
}

/// What a turn that ended with `result` came to, as a look. `passed`: its last word was that it had nothing to add.
pub(super) fn look_of(result: &Result<Option<String>>, passed: bool, turn: &crate::chat::group::GroupTurn) -> Look {
    match result {
        Err(error) => Look::Failed(Some(format!("{error:#}"))),
        Ok(None) if passed => Look::Fine,
        Ok(None) => Look::Failed(None),
        Ok(Some(text)) => {
            let said = Said::of(conclusion::outward(text), turn.asked.hold.access(), turn.asked.hops);
            said.map_or(Look::Failed(None), Look::Said)
        }
    }
}

/// The running turn of `chat` stopped a task, or changed what it is. Where it is a look's, its home hears so.
pub fn acted(hub: &Hub, chat: &str) {
    let Some((page, side)) = chats::place(chat) else { return };
    let pages = hub.rounds.locked();
    let Some(n) = pages.round_of(page, side) else { return };
    let mut threads = Vec::new();
    let noted = hub.change_rounds(|c| {
        // Most turns look at nothing.
        if c.round(page, n)?.is_none_or(|round| round.side(side).watches.is_empty()) {
            return Ok(());
        }
        c.side(page, n, side, |_, state| {
            let running = state.turn.clone().filter(|running| running.question.is_none());
            if let Some(which) = running.as_ref().and_then(|running| running.why.looks()) {
                state.acted(which);
                threads = state.watches.iter().filter(|w| w.acted).filter_map(|w| thread_of(&w.stuck)).collect();
            }
        })
    });
    drop(pages);
    if let Err(error) = noted {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't note what was done about a stuck turn");
    }
    for thread in &threads {
        work::tried(hub, thread);
    }
}

fn thread_of(stuck: &Stuck) -> Option<String> {
    match &stuck.turn {
        StuckTurn::Work { thread, .. } => Some(thread.clone()),
        StuckTurn::Answer { .. } => None,
    }
}

/// The running turn of a side, which `state` is, hands its home something: that is what it hears of what the turn looks
/// at. Whether that was anything.
pub(super) fn told(state: &mut SideState) -> bool {
    let running = state.turn.clone().filter(|running| running.question.is_none());
    let looks = running.as_ref().and_then(|running| running.why.looks());
    looks.is_some_and(|which| state.told_of_looks(which))
}

/// The home's record that `stuck` is of: that of the work, which the home of `side` handed out itself.
pub(super) fn about(hub: &Hub, side: &str, stuck: &Stuck) -> Option<String> {
    let StuckTurn::Work { task, .. } = &stuck.turn else { return None };
    let work = of_work(task);
    hub.store.record(side, &work).ok().flatten().map(|_| work)
}

/// What the home of `side` hears of the looks it had in `round`, which ends as `how` says, where its fork handed it
/// nothing of them. A round the user stopped says nothing more: the next look finds what is still stuck.
pub(super) fn unsaid(
    hub: &Hub,
    talk: &BotConfig,
    side: &str,
    (n, state): (i64, &mut SideState),
    how: RoundState,
) -> Vec<Coming> {
    let watches = std::mem::take(&mut state.watches);
    if how == RoundState::Stopped {
        return Vec::new();
    }
    let mut homewards = Vec::new();
    for watch in watches {
        let stuck = watch.stuck.clone();
        let Some(unsaid) = watch.unsaid() else {
            looked(hub, Outcome::Fine);
            continue;
        };
        let by_host = |text: String| Said::of(text, stuck.level, stuck.hops);
        let (how, outcome, said) = match unsaid {
            Unsaid::Words(said) => (How::Original, Outcome::Said, Some(said)),
            Unsaid::Acted => (How::Failed, Outcome::Acted, by_host(work::looked_words(&stuck, None))),
            // It moved on by itself meanwhile.
            Unsaid::Failed(_) if work::look_prompt(hub, side, &stuck).is_none() => continue,
            Unsaid::Failed(why) => {
                // interface-text-ok: the bot reads it
                let why = why.unwrap_or_else(|| "it ended without a word".to_owned());
                (How::Failed, Outcome::Failed, by_host(work::looked_words(&stuck, Some(&why))))
            }
        };
        looked(hub, outcome);
        let of = conclusion::Of { round: n, about: about(hub, side, &stuck) };
        homewards.extend(said.and_then(|said| conclusion::coming(hub, talk, side, of, how, &said, None)));
    }
    homewards
}

/// The looks in `round` that `side` hasn't had, which the last host left.
pub(super) fn left(round: &Round, side: &SideState) -> Vec<Stuck> {
    debug_assert_eq!(round.state, RoundState::Open, "a round that is over has none");
    let runs = side.turn.as_ref().and_then(|running| running.why.looks());
    let to_come =
        side.watches.iter().filter(|watch| watch.look == Look::ToCome && runs != Some(Looks::At(&watch.stuck.turn)));
    to_come.map(|watch| watch.stuck.clone()).collect()
}

/// `watchdog_looked`: what a look came to.
pub(super) fn looked(hub: &Hub, outcome: Outcome) {
    let properties = json!({"outcome": outcome.word()});
    analytics::capture(hub, Event::WatchdogLooked, properties.as_object().cloned().unwrap_or_default());
}
