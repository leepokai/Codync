//! Rounds: how a page runs (docs/features/conversations.md#rounds). A page is the one conversation of a set of
//! participants (`team::conversation`): a group the user made, two bots or several, a bot and its thread, two threads,
//! or one of them and somebody outside. Whatever is said there opens its round or joins the one that is open: the
//! user's words ([`user_says`]), something one side asks another ([`ask`]), a report on work handed out there
//! ([`report`]), a follow-up set there ([`follow_up`]). Each gives one side a turn in its fork, its chat for that page (`group::chats`), one side at a time:
//! the user's newest words first, everyone else in order. Only several that are asked the same answer at once, without
//! seeing each other's answers: for the user, all but the one that goes last ([`panel`]), for a bot, all of them. What
//! a fork's own agent leaves running in the background is part of its turn: the agent says what came of it, or is
//! asked ([`rested`]). A round is over when nobody has a turn
//! left to take, there or for something asked from it ([`settle`]); work under way holds none. What a side handed on
//! goes to its home then, and its fork ends; the next round starts from the user's rules and from fresh forks.
//!
//! The store keeps all of it (`store::rounds`), changed with what is due under one lock, so a host that stops anywhere
//! goes on from there ([`restore`]). The user's own limits on a group hold there too ([`limits`]).

mod ask;
mod away;
mod cards;
mod limits;
mod opening;
mod panel;
mod restart;
mod settle;
mod turn;
mod watch;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use ask::count_waiting;
#[cfg(test)]
pub(in crate::chat) use ask::tell;
pub(in crate::chat) use ask::told_at;
pub use ask::{
    Ask, End, Heard, Post, Progress, WaitsFor, ask, ask_each, asked_for_nothing, asked_of, end, gone, heard, post,
    progress, task_over, unanswered, waiting, waits, work_over,
};
pub(crate) use ask::{answer, answered_in_words, answering, end_after, open_questions, refused, takes_long, took};
pub use away::let_side_go;
pub use cards::{choose, place as card_place, put_up, take_down};
pub use opening::PAGE;
pub use restart::{restore, sweep, waited_for};
pub(crate) use settle::check_open;
pub use settle::{Handing, forget, stop, submit};
#[cfg(all(test, unix))]
pub use tests::on_users_words;
#[cfg(test)]
pub use tests::{put_asked, put_asked_on, turn_for_test};
pub use turn::{Ready, ended, lost_session, nth, own_turn, ready, rested, started, summarized, taken_over};
pub use watch::{Speaks, acted, flag, is_watched, speaking, watchdog};

use crate::LockExt;
use crate::analytics::{self, Event};
use crate::chat::group::{self, chats};
use crate::chat::team::conversation;
use crate::chat::work::Report;
use crate::hub::Hub;
use crate::store::rounds::{Cause, Levels, Panel, Question, Reported, Round, Running, Said, USER};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::anyhow;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long a page waits on one turn before it lets the next side speak; that turn goes on (a test shortens it).
const TURN_WAIT: Duration = Duration::from_mins(10);

/// What is due on every page, made again from the store as a host starts ([`restore`]).
pub struct Rounds {
    /// Held across each step of a round, so what is due and what the store keeps change together. Nothing that takes a
    /// box's lock (`chat::work`) is called under it: a task's end comes in from under that one ([`task_over`]).
    pages: Mutex<Pages>,
    wait: Mutex<Duration>,
}

impl Default for Rounds {
    fn default() -> Self {
        Self { pages: Mutex::default(), wait: Mutex::new(TURN_WAIT) }
    }
}

#[derive(Default)]
struct Pages {
    all: HashMap<String, Page>,
    /// Tells one turn from the next.
    turns: u64,
    /// The host just started and hasn't taken up what the last one left: nothing runs yet.
    held: bool,
}

#[derive(Default)]
struct Page {
    due: VecDeque<Due>,
    /// The turns under way: one, and any that ran past the wait.
    speaking: Vec<Speaking>,
    /// The sides whose agent still runs something in the background, past the turn that left it.
    busy: HashMap<String, Busy>,
    /// [`run`] goes through what is due.
    running: bool,
    /// The last answer to the user's words, for the push once everyone they asked had their turn.
    reply: Option<settle::Reply>,
}

/// What a side's agent left running, and says more of once it ends.
#[derive(Debug, Default)]
struct Busy {
    /// The question the turn that left it was part of answering.
    question: Option<String>,
    /// How far into its chain that turn was, or a later one that ended while it still ran.
    hops: u8,
}

/// A turn a side of a page has coming.
#[derive(Debug)]
struct Due {
    side: String,
    why: Cause,
    /// The question it is part of answering.
    question: Option<String>,
    /// How far into its chain it is, where nothing it reads says so ([`Busy::hops`]).
    hops: u8,
    /// It began before the host restarted, and how it goes on.
    left: Option<Left>,
    /// The user's messages it answers ([`Panel::words`]), and the place of the newest on the page.
    words: Vec<String>,
    seq: i64,
    /// The message that others are asked with too, who all answer at the same time.
    apart: Option<String>,
    /// It goes last on the user's message and reads what those said who answered it at the same time.
    last: bool,
}

/// How a turn the last host left goes on.
#[derive(Debug)]
enum Left {
    /// It runs on in its agent's shim, which this host took over, as this turn ([`Speaking::token`]); the rest tells
    /// when it ends.
    Running(u64, oneshot::Receiver<anyhow::Result<Option<String>>>),
    /// It was cut off, and goes on once in its session.
    CutOff,
}

impl Due {
    fn new(side: &str, why: Cause, question: Option<String>) -> Self {
        Self {
            side: side.to_owned(),
            why,
            question,
            hops: 0,
            left: None,
            words: Vec::new(),
            seq: 0,
            apart: None,
            last: false,
        }
    }

    /// `side`'s turn on the user's message that `panel` answers.
    fn for_user(side: &str, panel: &Panel) -> Self {
        let apart = panel.is_apart(side).then(|| panel.words.clone());
        let last = panel.last.as_deref() == Some(side);
        Self { words: vec![panel.words.clone()], seq: panel.seq, apart, last, ..Self::new(side, Cause::User, None) }
    }

    /// This turn on the user's message as `card` has it, whose side reads it as the answer to its card.
    fn reading(self, card: Self) -> Self {
        Self { why: card.why, question: card.question, ..self }
    }

    /// The turn of whoever `question` asks, in a message that asks `others` too or nobody else.
    fn asked(question: &Question, others: bool) -> Self {
        let apart = others.then(|| question.entry.clone());
        Self { apart, ..Self::new(&question.recipient, Cause::Question, Some(question.id.clone())) }
    }

    /// The turn `side` had in `round` as the last host stopped (`running`).
    fn again(side: &str, running: &Running, round: &Round) -> Self {
        let panels: Vec<&Panel> = running.words.iter().filter_map(|words| round.panel(words)).collect();
        let apart = panels.iter().find(|panel| panel.is_apart(side)).map(|panel| panel.words.clone());
        Self {
            words: running.words.clone(),
            seq: panels.iter().map(|panel| panel.seq).max().unwrap_or(0),
            apart: apart.filter(|_| matches!(running.why, Cause::User | Cause::Choice(_))),
            ..Self::new(side, running.why.clone(), running.question.clone())
        }
    }

    /// `side`'s agent is asked what came of what it left running.
    fn rested(side: &str, busy: Busy) -> Self {
        Self { hops: busy.hops, ..Self::new(side, Cause::Background, busy.question) }
    }
}

/// A turn under way.
struct Speaking {
    token: u64,
    side: String,
    question: Option<String>,
    /// Others answer the same now, and don't see what it says.
    apart: bool,
    /// What it handles, once its prompt is made.
    handles: Option<Handled>,
    /// Ends it, where it runs on another computer ([`away`]).
    stop: Option<Arc<tokio::sync::Notify>>,
}

/// What a turn handles.
struct Handled {
    /// The number of the round it is in. A Stop may close that before the turn ends, and another one follow.
    round: i64,
    /// The levels of the words, by whose they are ([`conversation::handled`]).
    levels: Levels,
    /// How many questions on the page led to it ([`Question::depth`]).
    depth: u32,
}

impl Handled {
    /// What a turn of `side` on `page` handles in `round`: all that was said there, and what it `brings` beside that.
    fn of(hub: &Hub, page: &BotConfig, side: &str, round: &Round, brings: &Levels, depth: u32) -> Self {
        let levels = round.levels.clone().with(brings);
        Self { round: round.n, levels: conversation::handled(hub, page, side, &levels), depth }
    }
}

/// A side's turn on a page as its actor takes it up (`group::GroupTurn::page`).
#[derive(Debug)]
pub struct Turn {
    why: Cause,
    question: Option<String>,
    token: u64,
    /// The user's messages it answers, and the message others answer at the same time ([`Due`]).
    words: Vec<String>,
    apart: Option<String>,
    /// How many questions on the page led to it.
    depth: u32,
    /// Who takes part, as its prompt says ([`crate::store::rounds::SideState::told`]).
    told: std::collections::BTreeMap<String, String>,
    /// It goes on with a turn a restart cut off.
    cut_off: bool,
    /// The round it is in, once [`ready`].
    round: i64,
    /// The questions whose answers it reads.
    reads: Vec<String>,
    /// What its home is owed of them if it hands on nothing, and which of them ended.
    owed: Option<(Vec<String>, Said)>,
    /// The home's record that what it reads is of, where that isn't the one of its round.
    about: Option<String>,
    /// The newest of the reports it reads.
    reported: Option<Reported>,
    /// What it reads there beside what its round has, which holds the rest of that round.
    brings: Levels,
    /// Whether some of what was said there is only said to be there (`SideState::left_out`).
    left_out: bool,
    /// Whether some of that comes under this computer's own row (`SideState::own_row`).
    own_row: bool,
    /// Its last word was that it has nothing to add.
    passed: bool,
    /// It reacted to a message there.
    reacted: bool,
    /// It began ([`started`]).
    begun: bool,
    /// Its question had ended before it began, so whoever asked hears nothing of what it reads.
    late: bool,
}

impl Turn {
    /// What it is for.
    pub const fn cause(&self) -> &Cause {
        &self.why
    }

    /// Whether it goes on with a turn a restart cut off.
    pub const fn is_cut_off(&self) -> bool {
        self.cut_off
    }

    /// The number of the round it is in, once [`ready`].
    pub const fn round(&self) -> i64 {
        self.round
    }

    /// Its last word was that it has nothing to add, which is said, unlike nothing at all.
    pub const fn passes(&mut self) {
        self.passed = true;
    }

    /// It reacted to a message there, which is an answer.
    pub const fn reacts(&mut self) {
        self.reacted = true;
    }

    /// Whether its agent has its prompt ([`started`]).
    pub const fn has_begun(&self) -> bool {
        self.begun
    }
}

impl Page {
    /// Whether a turn is due or under way as part of answering `question`, or what one left running still runs.
    fn answers(&self, question: &str) -> bool {
        let of = |q: Option<&String>| q.is_some_and(|q| q == question);
        self.due.iter().any(|due| of(due.question.as_ref()))
            || self.speaking.iter().any(|s| of(s.question.as_ref()))
            || self.busy.values().any(|busy| of(busy.question.as_ref()))
    }

    /// `side`'s running turn: its next one may wait with its actor already, its prompt not made yet.
    fn speaks(&self, side: &str) -> Option<&Speaking> {
        let mut turns = self.speaking.iter().filter(|s| s.side == side);
        turns.clone().find(|s| s.handles.is_some()).or_else(|| turns.next())
    }

    /// Nobody has a turn there.
    fn quiet(&self) -> bool {
        !self.running && self.due.is_empty() && self.speaking.is_empty() && self.busy.is_empty()
    }

    /// Adds `due`, unless a turn that waits already covers it: the same question, which may have come in while the host
    /// took up what the last one left ([`restore`]), the user's words a side hasn't read yet, answers to the same
    /// question. Reports on work for the same question share one turn.
    fn add(&mut self, due: Due) {
        for waiting in self.due.iter_mut().filter(|w| w.side == due.side && w.question == due.question) {
            if waiting.why == Cause::User && due.why == Cause::User {
                // One turn answers all the user said, but for one that others answer at the same time.
                let same = waiting.words == due.words;
                let alone = |due: &Due| due.left.is_none() && due.apart.is_none() && !due.last;
                if same || alone(waiting) && alone(&due) {
                    waiting.words.extend(due.words.into_iter().filter(|_| !same));
                    waiting.seq = waiting.seq.max(due.seq);
                    return;
                }
                continue;
            }
            match (&mut waiting.why, &due.why) {
                // One the last host left read them already.
                (Cause::Report(have), Cause::Report(more)) if more.iter().all(|report| have.contains(report)) => return,
                _ if waiting.left.is_some() => {}
                (Cause::Question, Cause::Question) | (Cause::Answers, Cause::Answers) => return,
                (Cause::Report(have), Cause::Report(more)) => {
                    have.extend(more.iter().filter(|report| !have.contains(report)).cloned().collect::<Vec<_>>());
                    return;
                }
                _ => {}
            }
        }
        self.due.push_back(due);
    }

    /// `side` has a turn for `why` from the last host, or had one: the reports it reads there came again as this host
    /// started (`work::restore`), and are nobody else's to read.
    fn has_read(&mut self, side: &str, why: &Cause) {
        for due in self.due.iter_mut().filter(|due| due.side == side) {
            if let Cause::Report(reports) = &mut due.why {
                reports.retain(|report| !why.reports().contains(report));
            }
        }
        self.due.retain(|due| !matches!(&due.why, Cause::Report(reports) if reports.is_empty()));
    }
}

/// What is still to come before a question that waits can be answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coming {
    /// Somebody's turn ([`Pages::live`]).
    Turn,
    /// Only work, or an answer that waits for work ([`ask::left_for`]).
    Work,
    Nothing,
}

impl Pages {
    fn page(&mut self, id: &str) -> &mut Page {
        self.all.entry(id.to_owned()).or_default()
    }

    /// The round that the running turn of `side` on `page` is in. None while its prompt isn't made.
    fn round_of(&self, page: &str, side: &str) -> Option<i64> {
        Some(self.all.get(page)?.speaks(side)?.handles.as_ref()?.round)
    }

    /// What is still to come for `question` (`open`: every open one), whose turn has the reports in `read` in hand.
    fn coming(&self, hub: &Hub, open: &[Question], question: &Question, read: &[Report]) -> Coming {
        if self.live(open, question) {
            Coming::Turn
        } else if ask::left_for(hub, open, question, read) {
            Coming::Work
        } else {
            Coming::Nothing
        }
    }

    /// Whether anybody still has a turn to take for `question`: on its page, at a computer that has it, or for what
    /// was asked for it in turn (`open`: every open question). Work under way, a computer that is away or takes over a
    /// day, and a session that reads its mail by itself have none.
    fn live(&self, open: &[Question], question: &Question) -> bool {
        question.waits()
            && (self.all.get(&question.page).is_some_and(|page| page.answers(&question.id))
                || question.letter.is_some() && question.under_way.is_none()
                || open
                    .iter()
                    .any(|q| q.serves.as_deref() == Some(&question.id) && (self.live(open, q) || q.returns())))
    }
}

impl Rounds {
    fn locked(&self) -> MutexGuard<'_, Pages> {
        self.pages.locked()
    }

    /// Nothing runs until [`restore`] took up what the last host left.
    pub fn hold(&self) {
        self.locked().held = true;
    }

    pub fn is_held(&self) -> bool {
        self.locked().held
    }

    fn wait(&self) -> Duration {
        *self.wait.locked()
    }

    #[cfg(test)]
    pub fn set_wait(&self, wait: Duration) {
        *self.wait.locked() = wait;
    }

    /// The question the running turn of `chat`, a side's chat for a page, is part of answering: what the turn starts
    /// (work, a follow-up, another question) is for it.
    pub fn question_of(&self, chat: &str) -> Option<String> {
        let (page, side) = chats::place(chat)?;
        self.locked().all.get(page)?.speaks(side)?.question.clone()
    }

    /// The levels of the words the running turn of `chat`, a side's chat for a page, handles, by whose they are. None for
    /// any other turn.
    pub fn handled(&self, chat: &str) -> Option<Levels> {
        let (page, side) = chats::place(chat)?;
        Some(self.locked().all.get(page)?.speaks(side)?.handles.as_ref()?.levels.clone())
    }

    /// The prompt of turn `token` on `page` is made, so that is what it handles.
    fn handles(&self, page: &str, token: u64, handled: Handled) {
        let mut pages = self.locked();
        let turn = pages.all.get_mut(page).and_then(|page| page.speaking.iter_mut().find(|s| s.token == token));
        if let Some(turn) = turn {
            turn.handles = Some(handled);
        }
    }

    /// Whether `side` has a turn under way or coming on `page`.
    pub fn has_turn(&self, page: &str, side: &str) -> bool {
        let pages = self.locked();
        let page = pages.all.get(page);
        page.is_some_and(|p| p.due.iter().any(|d| d.side == side) || p.speaking.iter().any(|s| s.side == side))
    }

    /// Whether others answer the same as the running turn of `chat`, a side's chat for its page, at this time
    /// ([`Speaking::apart`]).
    pub fn answers_apart(&self, chat: &str) -> bool {
        let pages = self.locked();
        chats::place(chat).and_then(|(page, side)| pages.all.get(page)?.speaks(side)).is_some_and(|turn| turn.apart)
    }

    /// How many questions on `page` led to the running turn of `side` there.
    fn depth(&self, page: &str, side: &str) -> u32 {
        let pages = self.locked();
        let turn = pages.all.get(page).and_then(|page| page.speaks(side)?.handles.as_ref());
        turn.map_or(0, |handled| handled.depth)
    }

    /// The next turns on `page`, more than one where several answer at once; none ends the run.
    fn next(&self, hub: &Hub, page: &str) -> Option<Next> {
        let mut pages = self.locked();
        let limit = limits::replies(hub, page);
        let mut token = pages.turns;
        let state = pages.all.get_mut(page)?;
        let mut picked = state.pick();
        if picked.is_empty() {
            state.running = false;
            return None;
        }
        let over = limit.filter(|limit| !state.has_places(&mut picked, limit.left));
        let mut due: Vec<Due> = picked.iter().rev().filter_map(|at| state.due.remove(*at)).collect();
        due.reverse();
        if let Some(limit) = over {
            return Some(Next::LeftOut(due, limit.max));
        }
        let turns: Vec<(u64, Due)> = due
            .into_iter()
            .map(|due| {
                if let Some(Left::Running(token, _)) = due.left {
                    // It speaks already ([`turn::taken_over`]).
                    return (token, due);
                }
                token += 1;
                state.speaking.push(Speaking {
                    token,
                    side: due.side.clone(),
                    question: due.question.clone(),
                    apart: due.apart.is_some(),
                    handles: None,
                    stop: None,
                });
                (token, due)
            })
            .collect();
        pages.turns = token;
        Some(Next::Turns(turns))
    }

    /// Turn `token` on `page` is over. Whether nothing said so before ([`turn::ended`]).
    fn done(&self, page: &str, token: u64) -> bool {
        let mut pages = self.locked();
        let Some(state) = pages.all.get_mut(page) else { return false };
        let before = state.speaking.len();
        state.speaking.retain(|s| s.token != token);
        state.speaking.len() < before
    }
}

/// Goes through what is due on `page`, unless that runs already or the host hasn't taken up the last one's rounds yet.
fn go(hub: &Hub, pages: &mut Pages, page: &str) {
    if pages.held {
        return;
    }
    let state = pages.all.get_mut(page).filter(|state| !state.running && !state.due.is_empty());
    let Some((state, hub)) = state.zip(hub.me()) else { return };
    state.running = true;
    let page = page.to_owned();
    tokio::spawn(async move { run(&hub, &page).await });
}

/// What comes next on a page ([`Rounds::next`]).
enum Next {
    Turns(Vec<(u64, Due)>),
    /// The user's limit on the group's replies leaves these no turn, at this many.
    LeftOut(Vec<Due>, usize),
}

impl Page {
    /// Which of what is due comes next, by its place: all that the last host left, then what the user wrote last, then
    /// what came first, with whatever else answers the same message at the same time.
    fn pick(&self) -> Vec<usize> {
        let all = |of: &dyn Fn(&Due) -> bool| -> Vec<usize> {
            self.due.iter().enumerate().filter(|(_, due)| of(due)).map(|(at, _)| at).collect()
        };
        let left = all(&|due| due.left.is_some());
        if !left.is_empty() || self.due.is_empty() {
            return left;
        }
        // The one that goes last on a message comes after those that answer it apart.
        let by_user = self.due.iter().enumerate().filter(|(_, due)| matches!(due.why, Cause::User | Cause::Choice(_)));
        let newest = by_user.max_by_key(|(at, due)| (due.seq, due.apart.is_some(), std::cmp::Reverse(*at)));
        let at = newest.map_or(0, |(at, _)| at);
        match &self.due[at].apart {
            Some(words) => all(&|due| due.apart.as_ref() == Some(words)),
            None => vec![at],
        }
    }

    /// Leaves of `picked` what still has a place under the user's limit, with `left` replies to go before those that are
    /// on their way, and what needs none. One is kept for whoever goes last. False when nothing is left: all of them are
    /// left out.
    fn has_places(&self, picked: &mut Vec<usize>, left: usize) -> bool {
        let needs_one = |due: &Due| due.left.is_none() && due.why.needs_place();
        let first = &self.due[picked[0]];
        let reads_them = |due: &Due| {
            needs_one(due) && due.apart.is_none() && due.words.iter().any(|words| Some(words) == first.apart.as_ref())
        };
        let kept = usize::from(self.due.iter().any(reads_them));
        let free = picked.iter().filter(|at| !needs_one(&self.due[**at])).count();
        let mut places = left.saturating_sub(self.speaking.len() + kept + free);
        let stays = |at: &usize| {
            let needs = needs_one(&self.due[*at]);
            let stays = !needs || places > 0;
            places = places.saturating_sub(usize::from(needs));
            stays
        };
        let some: Vec<usize> = picked.iter().copied().filter(stays).collect();
        if !some.is_empty() {
            *picked = some;
            return true;
        }
        false
    }
}

/// What is due, one after the other or several at once, until nothing is; then the round is over unless something else
/// keeps it.
async fn run(hub: &Arc<Hub>, page: &str) {
    while let Some(next) = hub.rounds.next(hub, page) {
        let turns = match next {
            Next::Turns(turns) => turns,
            Next::LeftOut(due, max) => {
                limits::left_out(hub, page, due, max);
                continue;
            }
        };
        let turns: Vec<_> = turns
            .into_iter()
            .map(|(token, due)| tokio::spawn(turn::take(hub.clone(), page.to_owned(), token, due)))
            .collect();
        let all = async {
            for turn in turns {
                let _ = turn.await;
            }
        };
        if tokio::time::timeout(hub.rounds.wait(), all).await.is_err() {
            tracing::info!(page, "a turn takes long; the next side speaks meanwhile");
        }
    }
    settle::said_last(hub, page);
    settle::settle(hub, page);
}

/// Joins `page`'s round with something that holds it by `levels`, or opens one, and gives `due`'s side its turn. False
/// when it is no side of that page any more, or the round couldn't be kept.
fn wake(hub: &Hub, page: &str, levels: &Levels, due: Due) -> bool {
    if !chats::member_of(hub, page, &due.side) {
        return false;
    }
    let by = due.why.word();
    let mut pages = hub.rounds.locked();
    let work = due.why.reports().last().map(Reported::of);
    let joined = hub.change_rounds(|c| {
        let (mut round, opened) = c.join(page, &due.side, levels)?;
        if opened && work.is_some() {
            round.work = work;
            c.save_round(&round)?;
        }
        if let Cause::Watchdog(stuck) = &due.why {
            c.side(page, round.n, &due.side, |_, state| state.watch(stuck))?;
        }
        Ok((round, opened))
    });
    if joined.is_ok() {
        pages.page(page).add(due);
        go(hub, &mut pages, page);
    }
    drop(pages);
    match joined {
        Ok((round, true)) => opened_by(hub, &round, by),
        Ok((_, false)) => {}
        Err(error) => {
            crate::analytics::errors::host_error!(hub, "couldn't open a round", error: &error, page);
            return false;
        }
    }
    true
}

/// `round_opened`: what kind of page, what opened it (`Cause::word`), at which level.
fn opened_by(hub: &Hub, round: &Round, by: &str) {
    let kind = conversation::get(&hub.store, &round.page).map(|page| conversation::kind(hub, &page));
    let properties = json!({"kind": kind, "by": by, "level": round.level().word()});
    analytics::capture(hub, Event::RoundOpened, properties.as_object().cloned().unwrap_or_default());
}

/// The user writes `data` on `page`: the message, in the round it opens or joins, with who answers it ([`panel`]) and
/// their turns, one of which reads it as the answer to a card of its that waits there. They speak once [`user_wrote`]
/// says so.
pub fn user_says(hub: &Hub, page: &BotConfig, data: &Value, elsewhere: Option<&Levels>) -> anyhow::Result<Entry> {
    let mut pages = hub.rounds.locked();
    let asked = panel::Asked::of(hub, page, data)?;
    let (id, round, opened, panel) = hub.change_rounds(|c| {
        let (mut round, opened) = c.join(&page.id, USER, elsewhere.unwrap_or(&Levels::default()))?;
        let id = c.add(&Lane::main(&page.id), EntryKind::User, c.max_turn(&page.id)? + 1, data)?;
        let panel = asked.panel(id.clone(), c.last_seq(&page.id)?);
        round.panels.push(panel.clone());
        (round.replies, round.limited) = (0, false);
        c.save_round(&round)?;
        Ok((id, round, opened, panel))
    })?;
    let entry = hub.store.entry(&id).ok_or_else(|| anyhow!("couldn't save the message"))?;
    let waits = !pages.page(&page.id).speaking.is_empty();
    for due in panel::due(&panel) {
        let beside = panel.seats.len() > 1;
        let answers = if elsewhere.is_none() {
            cards::typed(hub, (&page.id, round.n), (&due.side, beside), &entry, waits)
        } else {
            None
        };
        let due = match answers {
            Some(card) => due.reading(card),
            None => due,
        };
        pages.page(&page.id).add(due);
    }
    drop(pages);
    if opened {
        opened_by(hub, &round, Cause::User.word());
    }
    Ok(entry)
}

/// What the user just wrote on `page` ([`user_says`]) is handed on: its sides take their turns.
pub fn user_wrote(hub: &Hub, page: &BotConfig) {
    group::heard(hub, page);
    if page.conversation.is_some() {
        analytics::capture(hub, Event::ConversationMessaged, serde_json::Map::new());
    }
    go(hub, &mut hub.rounds.locked(), &page.id);
}

/// Let the same side session machinery that reads task reports read a run.
pub(crate) fn workflow(hub: &Hub, home: &str, page: &str, run: &str) -> bool {
    let due = Due::new(home, Cause::Workflow(run.to_owned()), None);
    wake(hub, page, &Levels::of_others(codync_network::Access::Ask), due)
}

/// `report`, on work `side` handed out from `page`, comes back to its fork there. False when it can't ([`wake`]): its
/// home takes it.
pub fn report(hub: &Hub, side: &str, page: &str, report: &Report) -> bool {
    let due = Due::new(side, Cause::Report(vec![report.clone()]), report.question().map(str::to_owned));
    wake(hub, page, &Levels::of_others(report.access()), due)
}

/// The follow-up `id` that `side` set on `page` for `question` is due there. False when it can't be ([`wake`]): its home
/// takes it.
pub fn follow_up(hub: &Hub, side: &str, page: &str, question: Option<String>, id: String) -> bool {
    wake(hub, page, &Levels::default(), Due::new(side, Cause::FollowUp(id), question))
}
