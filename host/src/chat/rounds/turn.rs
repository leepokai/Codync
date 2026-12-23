//! A side's turn on a page: handed to its fork when it is due ([`take`]), readied as the fork takes it up ([`ready`]),
//! written down once its agent has the prompt ([`started`]), and what it comes to ([`ended`]). What its agent still
//! runs in the background then is part of it: the agent begins a turn by itself about that ([`own_turn`]), or is asked
//! what came of it ([`rested`]).

use super::ask::{self, End};
use super::{Busy, Due, Left, Page, Pages, Speaking, Turn, Why, go, opening, settle};
use crate::access::Level;
use crate::agent::bot::{Cmd, NoticeStyle};
use crate::analytics::{self, Event};
use crate::chat::group::{self, Asked, GroupTurn, TurnKind, chats};
use crate::chat::team::{self, BotReply, Hold, conclusion, conversation};
use crate::chat::work::{self, Report};
use crate::hub::Hub;
use crate::prompt::{NoteKind, note};
use crate::store::rounds::{Back, Cause, Question, Reason, Reported, Round, RoundState, Running, Said, Via};
use crate::store::{BotConfig, EntryKind, INTERRUPTED, Lane};
use anyhow::{Result, anyhow};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::oneshot;

/// What a fork's turn comes to: what it said, or nothing.
type Ends = oneshot::Receiver<Result<Option<String>>>;

impl Turn {
    pub(super) const fn new(why: Why, question: Option<String>, token: u64) -> Self {
        Self {
            why,
            question,
            token,
            cut_off: false,
            round: 0,
            reads: vec![],
            owed: None,
            reported: None,
            held: Level::Allow,
            begun: false,
        }
    }

    /// As its side's fork on `page` takes it up, and what its end comes to. `hops`: how far into its chain it is.
    pub(super) fn on(self, page: &str, hops: u8) -> (GroupTurn, Ends) {
        let kind = match self.why {
            Why::User => TurnKind::Room,
            Why::Question => TurnKind::Request,
            Why::Answers => TurnKind::Reply,
            Why::Reports(_) | Why::Background => TurnKind::Report,
            Why::FollowUp(_) => TurnKind::FollowUp,
        };
        let (reply, ends) = oneshot::channel();
        let turn = GroupTurn {
            lane: Lane::main(page),
            asked: Asked::of(kind, None, hops),
            prompt: String::new(),
            shown: 0,
            epoch: 0,
            fresh: false,
            reply,
            answers: vec![],
            page: Some(self),
        };
        (turn, ends)
    }
}

/// Has `due`'s side take its turn on `page` and waits for its end, however long that takes. A turn that never runs
/// leaves nobody waiting.
pub(super) async fn take(hub: Arc<Hub>, page: String, token: u64, mut due: Due) {
    let ends = match due.left.take() {
        Some(Left::Running(_, ends)) => Ok(ends),
        left => hand_over(&hub, &page, token, &due, left.is_some()),
    };
    let ran = match ends {
        // What it came to was written down as it ended ([`ended`]).
        Ok(ends) => ends.await.map(drop).map_err(|_| anyhow!("it was stopped before it began")),
        Err(error) => {
            crate::analytics::errors::host_error!(
                &hub,
                "couldn't ready a side of a conversation",
                error: &error,
                page,
                side = due.side
            );
            let text = format!("{} couldn't answer here: {error:#}", hub.bot_name(&due.side));
            let data = json!({"text": text, "style": NoticeStyle::Error});
            hub.add_entry(&Lane::main(&page), EntryKind::Notice, hub.store.max_turn(&page), &data);
            Err(error)
        }
    };
    hub.rounds.done(&page, token);
    if let Err(error) = ran {
        if !hub.routines.stopping() {
            never_ran(&hub, &page, &due, &error);
        }
    } else if let Some(question) = &due.question {
        // Nothing may be left of what the turn was for: its question doesn't wait for it.
        ask::work_over(&hub, question, None);
    }
    settle::settle(&hub, &page);
}

/// Hands the turn to the fork `due`'s side has on `page`, which it starts when there is none.
fn hand_over(hub: &Arc<Hub>, page: &str, token: u64, due: &Due, cut_off: bool) -> Result<Ends> {
    let talk = conversation::get(&hub.store, page).ok_or_else(|| anyhow!("the conversation was deleted"))?;
    let side = side_of(hub, &talk, &due.side)?;
    let (chat, ..) = chats::sync(hub, page, &side)?;
    let turn = Turn { cut_off, ..Turn::new(due.why.clone(), due.question.clone(), token) };
    let (turn, ends) = turn.on(page, 0);
    hub.send_cmd(&chat, Cmd::Group(Box::new(turn)))?;
    Ok(ends)
}

/// `side` of `talk` as it is set up now.
fn side_of(hub: &Hub, talk: &BotConfig, side: &str) -> Result<BotConfig> {
    let row = hub.store.bot(side)?.filter(|row| !row.deleted && talk.members.iter().any(|m| m == side));
    Ok(row.ok_or_else(|| anyhow!("no longer in the conversation"))?.config)
}

/// The turn `due` stood for never ran: its question fails, its answers and reports go to the side's home, and its
/// follow-up is cancelled.
fn never_ran(hub: &Hub, page: &str, due: &Due, error: &anyhow::Error) {
    let fail = |hub: &Hub| {
        if let Some(id) = &due.question {
            ask::end(hub, id, &End::failed(Reason::NotStarted, team::no_reply::not_started(format!("{error:#}"))));
        }
    };
    match &due.why {
        Why::User => {}
        Why::Question | Why::Background => fail(hub),
        Why::Answers => {
            home_with_answers(hub, page, &due.side, due.question.as_deref());
            fail(hub);
        }
        Why::Reports(tasks) => {
            hand_home(hub, &due.side, page, due.question.as_deref(), &reports(hub, &due.side, tasks));
        }
        Why::FollowUp(id) => {
            fail(hub);
            hub.routines.drop_group_follow_up(hub, id);
        }
    }
}

/// Answers `side`'s fork on `page` won't read go to its chat: one held below Allow as a conclusion at its level, since
/// the chat itself is never held.
fn home_with_answers(hub: &Hub, page: &str, side: &str, question: Option<&str>) {
    let Ok(open) = hub.store.open_questions() else { return };
    let unread = ask::to_read(&hub.rounds.locked(), &open, side, page, question);
    for question in unread.iter().filter(|q| !q.waits()) {
        let reply = BotReply::of(hub, question, side);
        let over = if reply.hold().access().is_ceiling() {
            conclusion::answer_home(hub, side, page, &reply)
        } else {
            // A chat that took it says so as its turn on it begins.
            hub.send_cmd(side, Cmd::BotReply(reply)).is_err()
        };
        if over {
            ask::heard(hub, std::slice::from_ref(&question.id), &[]);
        }
    }
}

/// The reports of `side`'s `tasks` that haven't been told yet.
fn reports(hub: &Hub, side: &str, tasks: &[String]) -> Vec<Report> {
    tasks.iter().filter_map(|task| work::report_of(&hub.store, side, task)).collect()
}

/// `reports` go to `side`'s chat, each as a conclusion of its own, the page gets each task's line, and `question` ends
/// with them when nothing else is left for it.
fn hand_home(hub: &Hub, side: &str, page: &str, question: Option<&str>, reports: &[Report]) {
    for report in reports {
        group::speak::ended_line(hub, side, page, report);
        if conclusion::report_home(hub, side, Some(page), report) {
            work::reported(hub, side, std::slice::from_ref(&report.task));
        }
    }
    if let Some(question) = question {
        let came = came_to(reports);
        ask::work_over(hub, question, came.as_ref().map(|outcome| (outcome, strictest(reports).ceiling())));
    }
}

/// [`hand_home`] for `side`'s `tasks`, reports that wait for a turn on `page` which won't come.
pub(super) fn reports_home(hub: &Hub, page: &str, side: &str, tasks: &[String]) {
    hand_home(hub, side, page, None, &reports(hub, side, tasks));
}

/// How a turn its fork takes up stands ([`ready`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    /// It runs, `afresh` when the fork's session is from an earlier round, which goes first.
    Runs { afresh: bool },
    /// Nothing is left of what it was for.
    Over,
}

/// Readies `turn` as `side`'s fork takes it up: what it reads there, and what holds it, by the rules as they are now and
/// by what it reads. `session`: the fork has one.
pub fn ready(hub: &Hub, turn: &mut GroupTurn, side: &str, session: bool) -> Result<Ready> {
    let page = turn.lane.chat.clone();
    let talk = conversation::get(&hub.store, &page).ok_or_else(|| anyhow!("the conversation was deleted"))?;
    let me = side_of(hub, &talk, side)?;
    let round = open_round(hub, &page)?;
    let state = round.side(side);
    let of = turn.page.as_mut().ok_or_else(|| anyhow!("not a page's turn"))?;
    of.round = round.n;
    let rules = conversation::hold(hub, &talk, side);
    if of.cut_off {
        let cut = state.turn.as_ref().filter(|running| session && !running.cut);
        let cut = cut.ok_or_else(|| anyhow!(INTERRUPTED))?;
        if let Some(chain) = cut.follow_up {
            hub.routines.resume_follow_up(side, chain);
        }
        turn.prompt = note(NoteKind::Restart, &opening::cut_off(cut.why));
        (turn.asked.hops, turn.asked.hold, turn.shown) = (cut.hops, rules, state.read);
        return Ok(Ready::Runs { afresh: false });
    }
    let afresh = state.turns == 0 && session;
    let told = opening::Told { talk: &talk, round: &round, me: &me, state: &state, whole: afresh || !session };
    let open = hub.store.open_questions()?;
    let question = of.question.as_ref().and_then(|id| open.iter().find(|q| q.id == *id && q.waits()));
    let (lead, hops, brings) = match &of.why {
        Why::User => (opening::Lead::User, 0, Hold::FREE),
        Why::Question => {
            let Some(question) = question else {
                analytics::capture(hub, Event::BotRequestStoppedStarting, serde_json::Map::new());
                return Ok(Ready::Over);
            };
            let row = match &question.back {
                Back::Own { thread, .. } => work::ask_chat::row(hub, thread),
                _ => codync_network::Access::Allow,
            };
            (opening::Lead::Asked(question), question.hops, Hold::FREE.with_row(row))
        }
        Why::Answers => {
            let read = ask::to_read(&hub.rounds.locked(), &open, side, &page, of.question.as_deref());
            if read.is_empty() {
                return Ok(Ready::Over);
            }
            of.reads = read.iter().map(|q| q.id.clone()).collect();
            let replies: Vec<BotReply> = read.iter().map(|q| BotReply::of(hub, q, side)).collect();
            let hops = replies.iter().map(BotReply::hops).max().unwrap_or(0);
            let brings = replies.iter().fold(Hold::FREE, |hold, reply| hold.joined(reply.hold().of_answer()));
            if question.is_none() {
                of.owed = asked_at_home(&read, &replies, hops);
            }
            (opening::Lead::Answers { replies, question }, hops, brings)
        }
        Why::Reports(tasks) => {
            let reports = reports(hub, side, tasks);
            if reports.is_empty() {
                return Ok(Ready::Over);
            }
            let hops = reports.iter().map(|r| r.hops).max().unwrap_or(0);
            let brings = reports.iter().fold(Hold::FREE, |hold, r| hold.joined(Hold::message(r.access())));
            of.reported = reports.last().map(|r| Reported { title: r.title.clone(), failed: r.failed() });
            (opening::Lead::Work { prompt: work::report_prompt(&reports), question }, hops, brings)
        }
        Why::FollowUp(id) => {
            let Some(prompt) = hub.routines.begin_follow_up(hub, side, id)? else { return Ok(Ready::Over) };
            (opening::Lead::Work { prompt, question }, 0, Hold::FREE)
        }
        Why::Background => {
            // What it was for is over already.
            if of.question.is_some() && question.is_none() {
                return Ok(Ready::Over);
            }
            let hops = question.map_or(0, |question| question.hops);
            let prompt = note(NoteKind::ReportDue, opening::RESTED);
            (opening::Lead::Work { prompt, question }, hops, Hold::FREE)
        }
    };
    let said = opening::said(hub, &told, &lead, rules.joined(brings))?;
    of.held = Level::of(brings.joined(said.read).without_row());
    turn.asked.lead = Some(said.lead);
    turn.asked.hops = hops;
    turn.asked.hold = said.hold;
    turn.prompt = said.prompt;
    turn.shown = said.shown;
    turn.fresh = said.whole;
    if of.why == Why::User {
        turn.answers = said.answers;
    }
    Ok(Ready::Runs { afresh })
}

/// `page`'s open round, which a turn there is part of. None is left once a Stop overtook the turn: what it was to read
/// goes home then ([`ended`]).
fn open_round(hub: &Hub, page: &str) -> Result<Round> {
    hub.store.open_round(page)?.ok_or_else(|| anyhow!("the round is over"))
}

/// The session the fork was to go on in is gone, so the turn starts a new one: its prompt says all of it again.
pub fn lost_session(hub: &Hub, turn: &mut GroupTurn, side: &str) -> Result<()> {
    let page = turn.lane.chat.clone();
    let talk = conversation::get(&hub.store, &page).ok_or_else(|| anyhow!("the conversation was deleted"))?;
    let of = turn.page.as_mut().filter(|of| !of.cut_off).ok_or_else(|| anyhow!(INTERRUPTED))?;
    let me = side_of(hub, &talk, side)?;
    let round = open_round(hub, &page)?;
    let state = round.side(side);
    let told = opening::Told { talk: &talk, round: &round, me: &me, state: &state, whole: true };
    let lead = turn.asked.lead.clone().unwrap_or_default();
    let said = opening::said(hub, &told, &opening::Lead::Made(lead), turn.asked.hold)?;
    of.held = of.held.min(Level::of(said.read.without_row()));
    turn.prompt = said.prompt;
    turn.shown = said.shown;
    turn.asked.hold = said.hold;
    turn.fresh = true;
    Ok(())
}

/// The agent of `side`'s fork has the prompt of `turn`: the round says who speaks, held from now on to what that reads,
/// its question is taken up and the answers it reads are heard, all in one write.
pub fn started(hub: &Hub, turn: &mut GroupTurn, side: &str) {
    let page = turn.lane.chat.clone();
    // Another agent that stands in takes the same turn on.
    let Some(of) = turn.page.as_mut().filter(|of| !of.begun) else { return };
    of.begun = true;
    let running = Running {
        reports: if let Why::Reports(tasks) = &of.why { tasks.clone() } else { vec![] },
        cut: of.cut_off,
        follow_up: (of.why.cause() == Cause::FollowUp).then(|| hub.routines.follow_up_chain(side)).flatten(),
        ..Running::of(of.why.cause(), of.question.clone(), turn.asked.hops)
    };
    let (level, shown, cut) = (of.held, turn.shown, of.cut_off);
    let (owed, reported) = (of.owed.take(), of.reported.take());
    let (round, asked, reads) = (of.round, of.question.clone().filter(|_| of.why == Why::Question), of.reads.clone());
    let _pages = hub.rounds.locked();
    let saved = hub.change_rounds(|c| {
        c.side(&page, round, side, |round, side| {
            round.held(level);
            let state = round.sides.entry(side.to_owned()).or_default();
            state.turns += u32::from(!cut);
            state.read = state.read.max(shown);
            state.opened = true;
            state.turn = Some(running);
            if let Some(owed) = owed {
                state.owed = Some(owed.after(state.owed.take()));
            }
            if reported.is_some() {
                state.reported = reported;
            }
        })?;
        if let Some(mut question) = asked.map(|id| c.question(&id)).transpose()?.flatten().filter(Question::waits) {
            question.begun = true;
            question.lead = None;
            c.save(&question)?;
        }
        for id in &reads {
            if let Some(mut question) = c.question(id)? {
                ask::hear(&mut question);
                c.save(&question)?;
            }
        }
        Ok(())
    });
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't note a side's turn began", error: &error, page);
    }
    // Its asker's list of what runs says so (none for a question of a bot or thread here).
    if let Some(question) = &of.question {
        hub.assistant.started(question);
    }
}

/// Which of `side`'s turns in `page`'s open round `turn` is, as it begins. One that goes on after a restart is counted
/// already, and so is one its agent began by itself ([`started`]).
pub fn nth(hub: &Hub, page: &str, side: &str, turn: Option<&Turn>) -> u32 {
    let before = hub.store.open_round(page).ok().flatten().map_or(0, |round| round.side(side).turns);
    before + u32::from(!turn.is_some_and(|turn| turn.begun || turn.cut_off))
}

/// What a turn leaves of its question.
enum Fate {
    /// Somebody still has a turn to take for it.
    Waits,
    /// Only work is left to wait for.
    UnderWay,
    Over(End),
}

/// `side`'s fork ended `turn`, however it went, or couldn't start it. Its question is answered with what it said last
/// once nothing started for it is left, and whoever asked hears so. `left`: its agent still runs something in the
/// background, and says more once that ends: the round waits, and the question with it. A host going down leaves a turn
/// it cuts off as it is: the next one goes on with it.
pub fn ended(hub: &Hub, side: &str, turn: &GroupTurn, result: &Result<Option<String>>, left: bool) {
    if hub.routines.stopping() && result.is_err() {
        return;
    }
    let Some(of) = &turn.page else { return };
    let page = &turn.lane.chat;
    let chat = chats::id(page, side);
    let held = hub.ceilings.answers_at(&chat);
    let read: &[String] = if let Why::Reports(tasks) = &of.why { tasks } else { &[] };
    let reports = reports(hub, side, read);

    let mut pages = hub.rounds.locked();
    let over = pages.all.get_mut(page).map(|state| state.turn_over(side, turn, result, left));
    let (runs, waited) = over.unwrap_or_default();
    let open = hub.store.open_questions().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the open questions");
        Vec::new()
    });
    let question = of.question.as_ref().and_then(|id| open.iter().find(|q| q.id == *id && q.waits()));
    let fate = question.map(|question| {
        let said = Outcome { result, read, reports: &reports, begun: of.begun, held };
        said.fate(hub, &pages, &open, question)
    });
    let line = question.zip(fate.as_ref()).and_then(|(question, fate)| match fate {
        Fate::Over(end) => end.line(hub, question),
        Fate::Waits | Fate::UnderWay => None,
    });
    let said = result.as_ref().ok().and_then(Option::clone).map(|text| conclusion::outward(&text));
    // Whoever asked for the work hears what came of it; else its home does as the round ends, whatever its fork hands on.
    let owed = question.is_none().then(|| Said::of(came(&reports), strictest(&reports), turn.asked.hops)).flatten();
    let mut told = result.is_ok();
    let saved = hub.change_rounds(|c| {
        c.side(page, of.round, side, |round, side| {
            told &= question.is_some() || round.state == RoundState::Open;
            let state = round.sides.entry(side.to_owned()).or_default();
            state.turn = runs;
            if told && let Some(owed) = owed {
                state.owed = Some(owed.after(state.owed.take()));
            }
        })?;
        // What an earlier turn left running ended during this one, whose words are the last on it.
        let waited = waited.as_ref().map(|id| c.question(id)).transpose()?.flatten().filter(Question::waits);
        if let Some((mut waited, said)) = waited.zip(said.as_ref()) {
            waited.under_way.get_or_insert_default().say(said.clone(), Level::of(held));
            c.save(&waited)?;
        }
        let Some((question, fate)) = question.zip(fate.as_ref()) else { return Ok(None) };
        let Some(mut question) = c.question(&question.id)?.filter(Question::waits) else { return Ok(None) };
        match fate {
            Fate::Over(end) => ask::finish(c, &mut question, end, line.as_ref())?,
            Fate::Waits | Fate::UnderWay => {
                let so_far = question.under_way.get_or_insert_default();
                if let Some(said) = &said {
                    so_far.say(said.clone(), Level::of(held));
                }
                c.save(&question)?;
            }
        }
        Ok(Some(question))
    });
    if matches!(of.why, Why::User | Why::Background)
        && of.question.is_none()
        && let Some(text) = &said
    {
        pages.page(page).reply = Some((side.to_owned(), text.clone()));
    }
    let alert = pages.all.get_mut(page).filter(|state| !state.due.iter().any(|due| due.why == Why::User));
    let alert = alert.and_then(|state| state.reply.take());
    go(hub, &mut pages, page);
    drop(pages);

    match saved {
        Ok(Some(question)) if !question.waits() => ask::over(hub, &question),
        // Said once: it is under way, or was before.
        Ok(Some(question))
            if matches!(fate, Some(Fate::UnderWay)) && !question.under_way.as_ref().is_some_and(|u| u.told) =>
        {
            ask::tell(hub, &question);
        }
        Ok(_) => {}
        Err(error) => {
            crate::analytics::errors::host_error!(hub, "couldn't note how a side's turn ended", error: &error, page);
        }
    }
    if let Why::FollowUp(id) = &of.why {
        hub.routines.end_follow_up(side);
        if !of.begun {
            hub.routines.drop_group_follow_up(hub, id);
        }
    }
    if told {
        work::reported(hub, side, &reports.iter().map(|r| r.task.clone()).collect::<Vec<_>>());
    } else {
        // It couldn't read them, or a Stop closed its round first: they go home by themselves.
        hand_home(hub, side, page, None, &reports);
    }
    if result.is_err() && !of.begun && of.why == Why::Answers {
        home_with_answers(hub, page, side, of.question.as_deref());
    }
    if let Some(question) = waited {
        ask::work_over(hub, &question, None);
    }
    if let Some((side, text)) = alert {
        settle::alert(hub, page, &side, &text);
    }
    // One its agent began by itself has nobody else to look whether it was the last.
    settle::settle(hub, page);
}

impl Page {
    /// `side`'s `turn` is over. What its agent runs on with, if it does (`left`), for the round to say so; and the
    /// question an earlier turn waited with for what ended during this one.
    fn turn_over(
        &mut self,
        side: &str,
        turn: &GroupTurn,
        result: &Result<Option<String>>,
        left: bool,
    ) -> (Option<Running>, Option<String>) {
        let Some(of) = &turn.page else { return (None, None) };
        self.speaking.retain(|s| s.token != of.token);
        // One the last host left may end before the page gets to it: nothing is due of its question then.
        let its_own = |due: &&mut Due| matches!(due.left, Some(Left::Running(token, _)) if token == of.token);
        if let Some(due) = self.due.iter_mut().find(its_own) {
            due.question = None;
        }
        if left {
            // It is part of the turn that left it, however many come while it runs.
            let mine = || Busy { question: of.question.clone(), hops: turn.asked.hops };
            let busy = self.busy.entry(side.to_owned()).or_insert_with(mine);
            return (Some(Running::of(Cause::Background, busy.question.clone(), busy.hops)), None);
        }
        let Some(busy) = self.busy.remove(side) else { return (None, None) };
        if result.is_err() {
            // Nobody said what came of it.
            self.add(Due::new(side, Why::Background, busy.question));
            return (None, None);
        }
        (None, busy.question.filter(|question| of.question.as_ref() != Some(question)))
    }
}

/// `side`'s agent on `page` begins a turn by itself, mostly about what it left running there, which the turn then is
/// for. None while no round is open there: what it says just shows.
pub fn own_turn(hub: &Hub, page: &str, side: &str) -> Option<GroupTurn> {
    let mut turn = {
        let mut pages = hub.rounds.locked();
        let round = hub.store.open_round(page).ok().flatten()?;
        pages.turns += 1;
        let token = pages.turns;
        let state = pages.page(page);
        let Busy { question, hops } = state.busy.remove(side).unwrap_or_default();
        state.speaking.push(Speaking { token, side: side.to_owned(), question: question.clone() });
        let turn = Turn { round: round.n, ..Turn::new(Why::Background, question, token) };
        GroupTurn { shown: round.side(side).read, ..turn.on(page, hops).0 }
    };
    started(hub, &mut turn, side);
    Some(turn)
}

/// What `side`'s agent left running on `page` ended, was stopped or went with it, and no turn of its own is coming:
/// it is asked what came of that. Nothing to do when it left nothing.
pub fn rested(hub: &Hub, page: &str, side: &str) {
    if hub.routines.stopping() {
        return;
    }
    let mut pages = hub.rounds.locked();
    let Some(state) = pages.all.get_mut(page) else { return };
    if let Some(busy) = state.busy.remove(side) {
        state.add(Due::new(side, Why::Background, busy.question));
        go(hub, &mut pages, page);
    }
}

/// What the home asked itself, of `read` with `replies`, which it hears whether its fork hands it on or not: what its
/// thread said of finished work as it came, another answer with what it answers.
fn asked_at_home(read: &[Question], replies: &[BotReply], hops: u8) -> Option<Said> {
    let (mut answers, mut level) = (Vec::new(), Level::Allow);
    for (question, reply) in read.iter().zip(replies).filter(|(question, _)| !question.waits()) {
        if question.via == Via::Finished {
            answers.push(reply.original().to_owned());
        } else if question.for_home {
            answers.push(reply.words());
        } else {
            continue;
        }
        level = level.min(question.held);
    }
    Said::of(answers.join("\n\n"), level, hops)
}

/// What `reports` say, as they came: of a task that couldn't start again, that its earlier result stands.
fn came(reports: &[Report]) -> String {
    let words = reports.iter().map(|r| match &r.outcome {
        Err(_) if r.stayed_done => work::report_words(r),
        Ok(text) | Err(text) => text.clone(),
    });
    words.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// What `reports` come to by themselves: what they say, or why none of the work finished. None when they say nothing.
fn came_to(reports: &[Report]) -> Option<std::result::Result<String, String>> {
    let (words, finished) = (came(reports), !reports.iter().all(Report::failed));
    (!words.is_empty()).then_some(if finished { Ok(words) } else { Err(words) })
}

/// The strictest level among `reports`.
fn strictest(reports: &[Report]) -> Level {
    reports.iter().map(|r| Level::of(r.access())).min().unwrap_or(Level::Allow)
}

/// What a side's turn came to.
struct Outcome<'a> {
    result: &'a Result<Option<String>>,
    /// The tasks whose reports it was to read, and those reports.
    read: &'a [String],
    reports: &'a [Report],
    begun: bool,
    held: codync_network::Access,
}

impl Outcome<'_> {
    /// What it leaves of `question`, which it was part of answering.
    fn fate(&self, hub: &Hub, pages: &Pages, open: &[Question], question: &Question) -> Fate {
        // A report its fork had nothing to add to, or couldn't read, answers by itself.
        let original = came_to(self.reports);
        let text = match self.result {
            Err(error) if original.is_none() => return Fate::Over(self.failed(error)),
            Ok(Some(text)) => Some(conclusion::outward(text)),
            Ok(None) | Err(_) => None,
        };
        if pages.live(open, question) {
            return Fate::Waits;
        }
        // A thread waits for its bot's word on its question, not for work that word led to.
        let works = || ask::asked_on(open, question) || ask::left_for(hub, question, self.read);
        if question.via != Via::AskChat && works() {
            return Fate::UnderWay;
        }
        Fate::Over(match (text, original) {
            (Some(text), _) => End::Answered { text, held: self.held, shown: true },
            (None, Some(outcome)) => End::of_work(&outcome, self.held),
            (None, None) => End::said_last(question),
        })
    }

    fn failed(&self, error: &anyhow::Error) -> End {
        let why = format!("{error:#}");
        if why == INTERRUPTED {
            End::failed(Reason::Restart, INTERRUPTED)
        } else if self.begun {
            End::failed(Reason::Error, team::no_reply::did_not_finish(&why))
        } else {
            End::failed(Reason::NotStarted, team::no_reply::not_started(why))
        }
    }
}

/// The turn this host took over from the last one's shim, for `side`'s fork on `page`: its end reaches the page as any
/// turn's does. None when that page has no such turn any more, or took up without it already.
pub fn taken_over(hub: &Hub, page: &str, side: &str) -> Option<GroupTurn> {
    let mut pages = hub.rounds.locked();
    let round = hub.store.open_round(page).ok().flatten().filter(|_| pages.held)?;
    let state = round.side(side);
    let running = state.turn?;
    pages.turns += 1;
    let token = pages.turns;
    let why = why(&running);
    let turn = Turn { round: round.n, begun: true, ..Turn::new(why.clone(), running.question.clone(), token) };
    let (turn, ends) = turn.on(page, running.hops);
    let on = pages.page(page);
    on.speaking.push(Speaking { token, side: side.to_owned(), question: running.question.clone() });
    // It has the floor already: whatever else is due waits for it.
    on.due.push_front(Due { left: Some(Left::Running(token, ends)), ..Due::new(side, why, running.question) });
    drop(pages);
    if let Some(chain) = running.follow_up {
        hub.routines.resume_follow_up(side, chain);
    }
    Some(GroupTurn { shown: state.read, ..turn })
}

/// What a turn the last host left was for.
pub(super) fn why(running: &Running) -> Why {
    match running.why {
        Cause::User => Why::User,
        Cause::Question => Why::Question,
        Cause::Answers => Why::Answers,
        Cause::Report => Why::Reports(running.reports.clone()),
        // Begun, it is off the list.
        Cause::FollowUp => Why::FollowUp(String::new()),
        Cause::Background => Why::Background,
    }
}

/// `side`'s fork on `page` had its session summarized: its next turn says again what the page is and what was said.
pub fn summarized(hub: &Hub, page: &str, side: &str) {
    let _pages = hub.rounds.locked();
    let saved = hub.change_rounds(|c| {
        if let Some(mut round) = c.open_round(page)?
            && let Some(state) = round.sides.get_mut(side)
        {
            state.opened = false;
            c.save_round(&round)?;
        }
        Ok(())
    });
    if let Err(error) = saved {
        tracing::warn!(page, error = format!("{error:#}"), "couldn't note that a fork was summarized");
    }
}
