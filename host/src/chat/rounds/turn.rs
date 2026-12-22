//! A side's turn on a page: handed to its fork when it is due ([`take`]), readied as the fork takes it up ([`ready`]),
//! written down once its agent has the prompt ([`started`]), and what it comes to ([`ended`]).

use super::ask::{self, End};
use super::{Due, Left, Pages, Turn, Why, opening, settle};
use crate::access::Level;
use crate::agent::bot::{Cmd, NoticeStyle};
use crate::analytics::{self, Event};
use crate::chat::group::{self, Asked, GroupTurn, TurnKind, chats};
use crate::chat::team::{self, BotReply, Hold, conversation};
use crate::chat::work::{self, Report};
use crate::hub::Hub;
use crate::prompt::{NoteKind, note};
use crate::store::rounds::{Back, Cause, Question, Reason, Running, Said, UnderWay, Via};
use crate::store::{BotConfig, EntryKind, INTERRUPTED, Lane};
use anyhow::{Result, anyhow, ensure};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::oneshot;

/// What a fork's turn comes to: what it said, or nothing.
type Ends = oneshot::Receiver<Result<Option<String>>>;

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
                hub,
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
    if let Err(error) = ran
        && !hub.routines.stopping()
    {
        never_ran(&hub, &page, &due, &error);
    }
    settle::settle(&hub, &page);
}

/// Hands the turn to the fork `due`'s side has on `page`, which it starts when there is none.
fn hand_over(hub: &Arc<Hub>, page: &str, token: u64, due: &Due, cut_off: bool) -> Result<Ends> {
    let talk = conversation::get(&hub.store, page).ok_or_else(|| anyhow!("the conversation was deleted"))?;
    let side = side_of(hub, &talk, &due.side)?;
    let (chat, ..) = chats::sync(hub, page, &side)?;
    let (reply, ends) = oneshot::channel();
    let kind = match due.why {
        Why::User => TurnKind::Room,
        Why::Question => TurnKind::Request,
        Why::Answers => TurnKind::Reply,
        Why::Reports(_) => TurnKind::Report,
        Why::FollowUp(_) => TurnKind::FollowUp,
    };
    let turn = GroupTurn {
        lane: Lane::main(page),
        asked: Asked::of(kind, None, 0),
        prompt: String::new(),
        shown: 0,
        epoch: 0,
        fresh: false,
        reply,
        answers: vec![],
        page: Some(Turn {
            why: due.why.clone(),
            question: due.question.clone(),
            token,
            cut_off,
            round: 0,
            reads: vec![],
            owed: None,
            begun: false,
        }),
    };
    hub.send_cmd(&chat, Cmd::Group(turn))?;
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
        Why::Question => fail(hub),
        Why::Answers => {
            home_with_answers(hub, page, &due.side, due.question.as_deref());
            fail(hub);
        }
        Why::Reports(tasks) => {
            hand_home(hub, &due.side, page, due.question.as_deref(), &reports(hub, &due.side, tasks))
        }
        Why::FollowUp(id) => {
            hub.routines.drop_group_follow_up(hub, id);
            fail(hub);
        }
    }
}

/// Answers `side`'s fork on `page` won't read go to its chat, unless they are held: the page shows them.
fn home_with_answers(hub: &Hub, page: &str, side: &str, question: Option<&str>) {
    let Ok(open) = hub.store.open_questions() else { return };
    let unread = ask::to_read(&hub.rounds.locked(), &open, side, page, question);
    for question in unread.iter().filter(|q| !q.waits()) {
        let reply = BotReply::of(hub, question, side);
        if reply.hold().access().is_ceiling() || hub.send_cmd(side, Cmd::BotReply(reply)).is_err() {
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
        if team::conclusion::report_home(hub, side, Some(page), report) {
            work::reported(hub, side, std::slice::from_ref(&report.task));
        }
        if let Some(question) = question {
            ask::work_over(hub, question, &report.outcome, report.access());
        }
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

/// Readies `turn` as `side`'s fork takes it up: what it reads there, and what holds it. `session`: the fork has one.
pub fn ready(hub: &Hub, turn: &mut GroupTurn, side: &str, session: bool) -> Result<Ready> {
    let page = turn.lane.chat.clone();
    let talk = conversation::get(&hub.store, &page).ok_or_else(|| anyhow!("the conversation was deleted"))?;
    let me = side_of(hub, &talk, side)?;
    let Some(round) = hub.store.open_round(&page)? else { return Ok(Ready::Over) };
    let state = round.side(side);
    let of = turn.page.as_mut().ok_or_else(|| anyhow!("not a page's turn"))?;
    of.round = round.n;
    let hold = conversation::hold(hub, &talk, side);
    if of.cut_off {
        let cut = state.turn.as_ref().filter(|running| session && !running.cut);
        let cut = cut.ok_or_else(|| anyhow!(INTERRUPTED))?;
        if let Some(chain) = cut.follow_up {
            hub.routines.resume_follow_up(side, chain);
        }
        turn.prompt = note(NoteKind::Restart, &opening::cut_off(cut.why));
        (turn.asked.hops, turn.asked.hold, turn.shown) = (cut.hops, hold, state.read);
        return Ok(Ready::Runs { afresh: false });
    }
    let afresh = state.turns == 0 && session;
    let told = opening::Told { talk: &talk, round: &round, me: &me, state: &state, whole: afresh || !session };
    let open = hub.store.open_questions()?;
    let question = of.question.as_ref().and_then(|id| open.iter().find(|q| q.id == *id && q.waits()));
    let (lead, hops, hold) = match &of.why {
        Why::User => (opening::Lead::User, 0, hold),
        Why::Question => {
            let Some(question) = question else {
                analytics::capture(hub, Event::BotRequestStoppedStarting, serde_json::Map::new());
                return Ok(Ready::Over);
            };
            let row = match &question.back {
                Back::Own { thread, .. } => work::ask_chat::row(hub, thread),
                _ => codync_network::Access::Allow,
            };
            (opening::Lead::Asked(question), question.hops, hold.joined(Hold::FREE.with_row(row)))
        }
        Why::Answers => {
            let read = ask::to_read(&hub.rounds.locked(), &open, side, &page, of.question.as_deref());
            if read.is_empty() {
                return Ok(Ready::Over);
            }
            of.reads = read.iter().map(|q| q.id.clone()).collect();
            let replies: Vec<BotReply> = read.iter().map(|q| BotReply::of(hub, q, side)).collect();
            let hops = replies.iter().map(BotReply::hops).max().unwrap_or(0);
            let hold = replies.iter().fold(hold, |hold, reply| hold.joined(reply.hold().of_answer()));
            // What a home asked about its thread's finished work is its to hear, whether its fork hands it on or not.
            let finished = read.iter().zip(&replies).filter(|(q, _)| q.via == Via::Finished && !q.waits());
            let (answers, level) = finished.fold((Vec::new(), Level::Allow), |(mut words, level), (q, reply)| {
                words.push(reply.original().to_owned());
                (words, level.min(q.held))
            });
            of.owed = Said::of(answers.join("\n\n"), level, hops);
            (opening::Lead::Answers { replies, question }, hops, hold)
        }
        Why::Reports(tasks) => {
            let reports = reports(hub, side, tasks);
            if reports.is_empty() {
                return Ok(Ready::Over);
            }
            let hops = reports.iter().map(|r| r.hops).max().unwrap_or(0);
            let hold = reports.iter().fold(hold, |hold, r| hold.joined(Hold::message(r.access())));
            let level = reports.iter().map(|r| Level::of(r.access())).min().unwrap_or(Level::Allow);
            of.owed = Said::of(came(&reports), level, hops);
            (opening::Lead::Work { prompt: work::report_prompt(&reports), question }, hops, hold)
        }
        Why::FollowUp(id) => {
            let Some(prompt) = hub.routines.begin_follow_up(hub, side, id)? else { return Ok(Ready::Over) };
            (opening::Lead::Work { prompt, question }, 0, hold)
        }
    };
    let said = opening::said(hub, &told, &lead, hold)?;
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

/// The session the fork was to go on in is gone, so the turn starts a new one: its prompt says all of it again.
pub fn lost_session(hub: &Hub, turn: &mut GroupTurn, side: &str) -> Result<()> {
    let page = turn.lane.chat.clone();
    let talk = conversation::get(&hub.store, &page).ok_or_else(|| anyhow!("the conversation was deleted"))?;
    ensure!(turn.page.as_ref().is_some_and(|of| !of.cut_off), INTERRUPTED);
    let me = side_of(hub, &talk, side)?;
    let round = hub.store.open_round(&page)?.ok_or_else(|| anyhow!("the round is over"))?;
    let state = round.side(side);
    let told = opening::Told { talk: &talk, round: &round, me: &me, state: &state, whole: true };
    let lead = turn.asked.lead.clone().unwrap_or_default();
    let said = opening::said(hub, &told, &opening::Lead::Made(lead), turn.asked.hold)?;
    turn.prompt = said.prompt;
    turn.shown = said.shown;
    turn.asked.hold = turn.asked.hold.joined(said.hold);
    turn.fresh = true;
    Ok(())
}

/// The agent of `side`'s fork has the prompt of `turn`: the round says who speaks, held at least as strictly from now
/// on, its question is taken up and the answers it reads are heard, all in one write.
pub fn started(hub: &Hub, turn: &mut GroupTurn, side: &str) {
    let page = turn.lane.chat.clone();
    let Some(of) = turn.page.as_mut() else { return };
    of.begun = true;
    let running = Running {
        why: of.why.cause(),
        question: of.question.clone(),
        reports: if let Why::Reports(tasks) = &of.why { tasks.clone() } else { vec![] },
        cut: of.cut_off,
        follow_up: (of.why.cause() == Cause::FollowUp).then(|| hub.routines.follow_up_chain(side)).flatten(),
        hops: turn.asked.hops,
    };
    let (level, shown, cut) = (Level::of(turn.asked.hold.without_row()), turn.shown, of.cut_off);
    let owed = of.owed.take();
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

/// What a turn leaves of its question.
enum Fate {
    /// Somebody still has a turn to take for it.
    Waits,
    /// Only work is left to wait for.
    UnderWay,
    Over(End),
}

/// `side`'s fork ended `turn`, however it went, or couldn't start it. Its question is answered with what it said last
/// once nothing started for it is left, and whoever asked hears so. A host going down leaves a turn it cuts off as it
/// is: the next one goes on with it.
pub fn ended(hub: &Hub, side: &str, turn: &GroupTurn, result: &Result<Option<String>>) {
    if hub.routines.stopping() && result.is_err() {
        return;
    }
    let Some(of) = &turn.page else { return };
    let page = &turn.lane.chat;
    let chat = chats::id(page, side);
    let held = hub.ceilings.answers_at(&chat);
    let reports = if let Why::Reports(tasks) = &of.why { reports(hub, side, tasks) } else { vec![] };
    // A report its fork had nothing to add to, or couldn't read, answers by itself.
    let original = (!reports.is_empty()).then(|| came(&reports));

    let mut pages = hub.rounds.locked();
    if let Some(state) = pages.all.get_mut(page) {
        state.speaking.retain(|s| s.token != of.token);
    }
    let open = hub.store.open_questions().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the open questions");
        Vec::new()
    });
    let question = of.question.as_ref().and_then(|id| open.iter().find(|q| q.id == *id && q.waits()));
    let fate = question.map(|question| {
        let said = Outcome { result, original: original.as_deref(), begun: of.begun, held };
        said.fate(hub, &pages, &open, question)
    });
    let line = question.zip(fate.as_ref()).and_then(|(question, fate)| match fate {
        Fate::Over(end) => end.line(hub, question),
        Fate::Waits | Fate::UnderWay => None,
    });
    let said = result.as_ref().ok().and_then(Option::clone).map(|text| team::conclusion::outward(&text));
    let saved = hub.change_rounds(|c| {
        c.side(page, of.round, side, |round, side| {
            let state = round.sides.entry(side.to_owned()).or_default();
            state.turn = None;
            // Reports it couldn't read go home by themselves.
            if result.is_err() && !reports.is_empty() {
                state.owed = None;
            }
        })?;
        let Some((question, fate)) = question.zip(fate.as_ref()) else { return Ok(None) };
        let Some(mut question) = c.question(&question.id)?.filter(Question::waits) else { return Ok(None) };
        match fate {
            Fate::Over(end) => ask::finish(c, &mut question, end, line.as_ref())?,
            Fate::Waits | Fate::UnderWay => {
                let before = question.under_way.take().unwrap_or_default();
                question.under_way = Some(UnderWay { said: said.clone().or(before.said), told: before.told });
                c.save(&question)?;
            }
        }
        Ok(Some(question))
    });
    if of.why == Why::User
        && let Some(text) = &said
    {
        pages.page(page).reply = Some((side.to_owned(), text.clone()));
    }
    let alert = pages.all.get_mut(page).filter(|state| !state.due.iter().any(|due| due.why == Why::User));
    let alert = alert.and_then(|state| state.reply.take());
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
    if of.why.cause() == Cause::FollowUp {
        hub.routines.end_follow_up(side);
    }
    if result.is_ok() {
        work::reported(hub, side, &reports.iter().map(|r| r.task.clone()).collect::<Vec<_>>());
    } else {
        hand_home(hub, side, page, None, &reports);
        if !of.begun && of.why == Why::Answers {
            home_with_answers(hub, page, side, of.question.as_deref());
        }
    }
    if let Some((side, text)) = alert {
        settle::alert(hub, page, &side, &text);
    }
}

/// What `reports` say, as they came.
fn came(reports: &[Report]) -> String {
    let words = reports.iter().map(|r| r.outcome.as_ref().unwrap_or_else(|why| why).as_str());
    words.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// What a side's turn came to.
struct Outcome<'a> {
    result: &'a Result<Option<String>>,
    /// The reports it read, as they came.
    original: Option<&'a str>,
    begun: bool,
    held: codync_network::Access,
}

impl Outcome<'_> {
    /// What it leaves of `question`, which it was part of answering.
    fn fate(&self, hub: &Hub, pages: &Pages, open: &[Question], question: &Question) -> Fate {
        let original = self.original.filter(|text| !text.is_empty());
        let text = match self.result {
            Err(error) if original.is_none() => return Fate::Over(self.failed(error)),
            Ok(Some(text)) => Some(team::conclusion::outward(text)),
            Ok(None) | Err(_) => None,
        };
        if pages.live(open, question) {
            return Fate::Waits;
        }
        // A thread waits for its bot's word on its question, not for work that word led to.
        if question.via != Via::AskChat && (ask::asked_on(open, question) || ask::left_for(hub, question)) {
            return Fate::UnderWay;
        }
        let shown = text.is_some();
        let before = question.under_way.as_ref().and_then(|u| u.said.clone());
        Fate::Over(match text.or_else(|| original.map(str::to_owned)).map(|text| (text, shown)) {
            Some((text, shown)) => End::Answered { text, held: self.held, shown },
            // It said it on an earlier turn: the page has the words.
            None => match before {
                Some(text) => End::Answered { text, held: self.held, shown: true },
                None => End::Passed,
            },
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
/// turn's does. None when that page has no such turn any more.
pub fn taken_over(hub: &Hub, page: &str, side: &str) -> Option<(GroupTurn, Running)> {
    let mut pages = hub.rounds.locked();
    let round = hub.store.open_round(page).ok().flatten()?;
    let state = round.side(side);
    let running = state.turn?;
    pages.turns += 1;
    let token = pages.turns;
    let (reply, ends) = oneshot::channel();
    let why = why(&running);
    let due = Due {
        side: side.to_owned(),
        why: why.clone(),
        question: running.question.clone(),
        left: Some(Left::Running(token, ends)),
    };
    // It has the floor already: whatever else is due waits for it.
    pages.page(page).due.push_front(due);
    let kind = match running.why {
        Cause::User => TurnKind::Room,
        Cause::Question => TurnKind::Request,
        Cause::Answers => TurnKind::Reply,
        Cause::Report => TurnKind::Report,
        Cause::FollowUp => TurnKind::FollowUp,
    };
    let turn = GroupTurn {
        lane: Lane::main(page),
        asked: Asked::of(kind, None, running.hops),
        prompt: String::new(),
        shown: state.read,
        epoch: 0,
        fresh: false,
        reply,
        answers: vec![],
        page: Some(Turn {
            why,
            question: running.question.clone(),
            token,
            cut_off: false,
            round: round.n,
            reads: vec![],
            owed: None,
            begun: true,
        }),
    };
    Some((turn, running))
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
