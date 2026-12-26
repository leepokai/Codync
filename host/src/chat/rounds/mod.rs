//! Rounds: how a page of two sides runs (docs/features/conversations.md#rounds). A page is the one conversation of a set
//! of participants (`team::conversation`): two bots, a bot and its thread, two threads, or one of them and somebody
//! outside. Whatever is said there opens its round or joins the one that is open: the user's words ([`user_says`]),
//! something one side asks the other ([`ask`]), a report on work handed out there ([`report`]), a follow-up set there
//! ([`follow_up`]). Each gives one side a turn in its fork, its chat for that page (`group::chats`), one side at a time:
//! the user's newest words first, everyone else in order. What a fork's own agent leaves running in the background is
//! part of its turn: the agent says what came of it, or is asked ([`rested`]). A round is over when nobody has a turn
//! left to take, there or for something asked from it ([`settle`]); work under way holds none. What a side handed on
//! goes to its home then, and its fork ends; the next round starts from the user's rules and from fresh forks.
//!
//! The store keeps all of it (`store::rounds`), changed with what is due under one lock, so a host that stops anywhere
//! goes on from there ([`restore`]). Groups with several members keep their own path (`chat::group`).

mod ask;
mod cards;
mod opening;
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
    Ask, End, Heard, WaitsFor, ask, asked_for_nothing, asked_of, end, gone, heard, task_over, waiting, waits, work_over,
};
pub(crate) use ask::{answer, answered_in_words, answering, end_after, open_questions, refused, takes_long, took};
pub use cards::{choose, place as card_place, put_up, take_down};
pub use opening::PAGE;
pub use restart::{restore, sweep, waited_for};
pub(crate) use settle::check_open;
pub use settle::{Handing, forget, stop, submit};
#[cfg(all(test, unix))]
pub use tests::on_users_words;
#[cfg(test)]
pub use tests::{put_asked, turn_for_test};
pub use turn::{Ready, ended, lost_session, nth, own_turn, ready, rested, started, summarized, taken_over};
pub use watch::{Speaks, acted, flag, is_watched, speaking, watchdog};

use crate::LockExt;
use crate::analytics::{self, Event};
use crate::chat::group::{self, chats};
use crate::chat::team::conversation;
use crate::chat::work::{self, Report};
use crate::hub::Hub;
use crate::store::rounds::{Cause, Levels, Question, Reported, Round, Said, USER};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::anyhow;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long a page waits on one turn before it lets the next side speak; that turn goes on (a test shortens it).
const TURN_WAIT: Duration = Duration::from_mins(10);

/// What is due on every page of two sides, made again from the store as a host starts ([`restore`]).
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
    reply: Option<(String, String)>,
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
        Self { side: side.to_owned(), why, question, hops: 0, left: None }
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
    /// What it handles, once its prompt is made.
    handles: Option<Handled>,
}

/// What a turn handles.
struct Handled {
    /// The number of the round it is in. A Stop may close that before the turn ends, and another one follow.
    round: i64,
    /// The levels of the words, by whose they are ([`conversation::handled`]).
    levels: Levels,
}

impl Handled {
    /// What a turn of `side` on `page` handles in `round`: all that was said there, and what it `brings` beside that.
    fn of(hub: &Hub, page: &BotConfig, side: &str, round: &Round, brings: &Levels) -> Self {
        let levels = round.levels.clone().with(brings);
        Self { round: round.n, levels: conversation::handled(hub, page, side, &levels) }
    }
}

/// A side's turn on a page as its actor takes it up (`group::GroupTurn::page`).
#[derive(Debug)]
pub struct Turn {
    why: Cause,
    question: Option<String>,
    token: u64,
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
            match (&mut waiting.why, &due.why) {
                // One the last host left read them already.
                (Cause::Report(have), Cause::Report(more)) if more.iter().all(|report| have.contains(report)) => return,
                _ if waiting.left.is_some() => {}
                (Cause::Question, Cause::Question) | (Cause::User, Cause::User) | (Cause::Answers, Cause::Answers) => {
                    return;
                }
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
    #[cfg(test)]
    pub fn has_turn(&self, page: &str, side: &str) -> bool {
        let pages = self.locked();
        let page = pages.all.get(page);
        page.is_some_and(|p| p.due.iter().any(|d| d.side == side) || p.speaking.iter().any(|s| s.side == side))
    }

    /// The next turn on `page`: one the last host left, then the user's words, then what came first; none ends the run.
    fn next(&self, page: &str) -> Option<(u64, Due)> {
        let mut pages = self.locked();
        pages.turns += 1;
        let next = pages.turns;
        let state = pages.all.get_mut(page)?;
        let first = |of: fn(&Due) -> bool| state.due.iter().position(of);
        let at = first(|due| due.left.is_some())
            .or_else(|| first(|due| matches!(due.why, Cause::User | Cause::Choice(_))))
            .unwrap_or(0);
        let Some(due) = state.due.remove(at) else {
            state.running = false;
            return None;
        };
        if let Some(Left::Running(token, _)) = due.left {
            // It speaks already ([`turn::taken_over`]).
            return Some((token, due));
        }
        let (side, question) = (due.side.clone(), due.question.clone());
        state.speaking.push(Speaking { token: next, side, question, handles: None });
        Some((next, due))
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

/// One turn after the other until none is due, then the round is over unless something else keeps it.
async fn run(hub: &Arc<Hub>, page: &str) {
    while let Some((token, due)) = hub.rounds.next(page) {
        let turn = tokio::spawn(turn::take(hub.clone(), page.to_owned(), token, due));
        if tokio::time::timeout(hub.rounds.wait(), turn).await.is_err() {
            tracing::info!(page, "a turn takes long; the next side speaks meanwhile");
        }
    }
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

/// The sides of `page` that the user's `words` there are for: those they name, by what the page calls them, or answer,
/// else every side.
fn meant(hub: &Hub, page: &BotConfig, words: &Entry) -> Vec<String> {
    let mut sides = group::members(hub, page);
    for side in &mut sides {
        // A thread goes by its task there, not by its bot's name.
        side.name = work::side_name(&hub.store, side);
    }
    group::responders(&sides, std::slice::from_ref(words)).into_iter().map(|side| side.id.clone()).collect()
}

/// The user writes `data` on `page`: the message, in the round it opens or joins, and a turn coming for whom it is meant
/// ([`meant`]), who reads it as the answer to a card of theirs that waits there. They speak once [`user_wrote`] says so.
pub fn user_says(hub: &Hub, page: &BotConfig, data: &Value) -> anyhow::Result<Entry> {
    let mut pages = hub.rounds.locked();
    let (id, n, round) = hub.change_rounds(|c| {
        let (round, opened) = c.join(&page.id, USER, &Levels::default())?;
        let id = c.add(&Lane::main(&page.id), EntryKind::User, c.max_turn(&page.id)? + 1, data)?;
        Ok((id, round.n, opened.then_some(round)))
    })?;
    let entry = hub.store.entry(&id).ok_or_else(|| anyhow!("couldn't save the message"))?;
    let waits = !pages.page(&page.id).speaking.is_empty();
    for side in meant(hub, page, &entry) {
        let answers = cards::typed(hub, &page.id, n, &side, &entry, waits);
        pages.page(&page.id).add(answers.unwrap_or_else(|| Due::new(&side, Cause::User, None)));
    }
    drop(pages);
    if let Some(round) = round {
        opened_by(hub, &round, Cause::User.word());
    }
    Ok(entry)
}

/// What the user just wrote on `page` ([`user_says`]) is handed on: its sides take their turns.
pub fn user_wrote(hub: &Hub, page: &BotConfig) {
    group::heard(hub, page);
    analytics::capture(hub, Event::ConversationMessaged, serde_json::Map::new());
    go(hub, &mut hub.rounds.locked(), &page.id);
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
