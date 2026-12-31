//! A side's turn on a page: handed to its fork when it is due ([`take`]), readied as the fork takes it up ([`ready`]),
//! written down once its agent has the prompt ([`started`]), and what it comes to ([`ended`]). What its agent still
//! runs in the background then is part of it: the agent begins a turn by itself about that ([`own_turn`]), or is asked
//! what came of it ([`rested`]).

use super::ask::{self, End, Heard};
use super::{
    Busy, Coming, Due, Handled, Left, Page, Pages, Speaking, Turn, away, cards, go, opening, panel, settle, watch,
};
use crate::access::stricter;
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::group::{self, Asked, GroupTurn, TurnKind, chats};
use crate::chat::team::{self, BotReply, Hold, conclusion, conversation};
use crate::chat::work::{self, Report};
use crate::hub::Hub;
use crate::prompt::{NoteKind, note};
use crate::remote::push::AlertSource;
use crate::store::rounds::records::{of_round, of_work};
use crate::store::rounds::{
    Cause, ForHome, Levels, Question, Reason, Reported, Round, RoundState, Running, Said, Seated, Stands, State, Via,
};
use crate::store::{BotConfig, INTERRUPTED, Lane};
use anyhow::{Result, anyhow};
use codync_network::Access;
use std::sync::Arc;
use tokio::sync::oneshot;

/// What a fork's turn comes to: what it said, or nothing.
type Ends = oneshot::Receiver<Result<Option<String>>>;

impl Turn {
    pub(super) fn new(why: Cause, question: Option<String>, token: u64) -> Self {
        Self {
            why,
            question,
            token,
            words: vec![],
            apart: None,
            depth: 1,
            told: std::collections::BTreeMap::new(),
            cut_off: false,
            round: 0,
            reads: vec![],
            owed: None,
            about: None,
            reported: None,
            brings: Levels::default(),
            left_out: false,
            own_row: false,
            passed: false,
            reacted: false,
            begun: false,
            late: false,
        }
    }

    /// The turn `token` that `due` stood for. `cut_off`: a restart cut it off.
    pub(super) fn of(due: &Due, token: u64, cut_off: bool) -> Self {
        let (words, apart) = (due.words.clone(), due.apart.clone());
        Self { words, apart, cut_off, ..Self::new(due.why.clone(), due.question.clone(), token) }
    }

    /// The place on the page of the message that others answer at the same time, past which it reads nothing.
    fn reads_to(&self, hub: &Hub) -> Option<i64> {
        Some(hub.store.entry(self.apart.as_deref()?)?.seq)
    }

    /// Its prompt, made for `told`, brings `brings` beside what its round has: it handles all of that. `left_out`: some
    /// of what was said there is only said to be there.
    fn reads(&mut self, hub: &Hub, told: &opening::Told<'_>, brings: Levels, left_out: bool) {
        let handled = Handled::of(hub, told.talk, &told.me.id, told.round, &brings, self.depth);
        self.brings = brings;
        self.left_out = left_out;
        hub.rounds.handles(&told.talk.id, self.token, handled);
    }

    /// As its side's fork on `page` takes it up, and what its end comes to. `hops`: how far into its chain it is.
    pub(super) fn on(self, page: &str, hops: u8) -> (GroupTurn, Ends) {
        let kind = match self.why {
            Cause::User => TurnKind::Room,
            Cause::Choice(_) if self.question.is_none() => TurnKind::Room,
            Cause::Question | Cause::Answers | Cause::Choice(_) => TurnKind::Exchange,
            Cause::Report(_) | Cause::Workflow(_) | Cause::Background => TurnKind::Report,
            Cause::FollowUp(_) => TurnKind::FollowUp,
            Cause::Watchdog(_) => TurnKind::Watchdog,
        };
        let (reply, ends) = oneshot::channel();
        let turn = GroupTurn {
            lane: Lane::main(page),
            asked: Asked::of(kind, hops),
            prompt: String::new(),
            shown: 0,
            fresh: false,
            reply,
            answers: vec![],
            page: self,
        };
        (turn, ends)
    }
}

/// Has `due`'s side take its turn on `page` and waits for its end, however long that takes. A turn that never runs
/// leaves nobody waiting.
pub(super) async fn take(hub: Arc<Hub>, page: String, token: u64, mut due: Due) {
    let begun = due.left.is_some();
    let talk = conversation::get(&hub.store, &page);
    if let Some(member) = talk.as_ref().and_then(|talk| talk.remote(&due.side)) {
        let ran = away::take(&hub, &page, member, token, &due).await;
        return over(&hub, &page, token, &due, begun, ran);
    }
    let ends = match due.left.take() {
        Some(Left::Running(_, ends)) => Ok(ends),
        left => hand_over(&hub, &page, token, &due, left.is_some()),
    };
    let ran = match ends {
        // What it came to was written down as it ended ([`ended`]).
        Ok(ends) => ends.await.map(drop).map_err(|_| anyhow!("it was stopped before it began")),
        // A host going down has no fork left to hand it to: the next one takes it up ([`super::restore`]).
        Err(error) if hub.routines.stopping() => Err(error),
        Err(error) => {
            crate::analytics::errors::host_error!(
                &hub,
                "couldn't ready a side of a conversation",
                error: &error,
                page,
                side = due.side
            );
            group::couldnt_answer(&hub, &Lane::main(&page), &hub.bot_name(&due.side), &error);
            Err(error)
        }
    };
    over(&hub, &page, token, &due, begun, ran);
}

/// Turn `token` on `page`, which `due` stood for, is over, or never ran here. `begun`: the last host had begun it.
pub(super) fn over(hub: &Hub, page: &str, token: u64, due: &Due, begun: bool, ran: Result<()>) {
    let unsaid = hub.rounds.done(page, token);
    // One that ran says so as it ends ([`ended`]).
    let looks = unsaid || ran.is_err();
    // The next host takes up what this one cuts off as it goes down.
    let left = ran.is_err() && hub.routines.stopping();
    match (ran, &due.question) {
        (Err(_), _) if left => {}
        (Err(error), _) => never_ran(hub, page, due, begun, &error),
        // Nothing was left of what it was for ([`Ready::Over`]): its question doesn't wait for it.
        (Ok(()), Some(question)) if unsaid => ask::work_over(hub, question, None),
        (Ok(()), _) => {}
    }
    if unsaid && !left {
        panel::never_went(hub, page, &due.side, &due.words, Stands::Passed);
    }
    if looks {
        watch::over(hub, page, &due.side);
    }
    settle::settle(hub, page);
}

/// Hands the turn to the fork `due`'s side has on `page`, which it starts when there is none.
fn hand_over(hub: &Arc<Hub>, page: &str, token: u64, due: &Due, cut_off: bool) -> Result<Ends> {
    let talk = conversation::get(&hub.store, page).ok_or_else(|| anyhow!("the conversation was deleted"))?;
    let side = side_of(hub, &talk, &due.side)?;
    let chat = chats::sync(hub, page, &side)?;
    let (turn, ends) = Turn::of(due, token, cut_off).on(page, due.hops);
    hub.send_cmd(&chat, Cmd::Group(Box::new(turn)))?;
    Ok(ends)
}

/// `side` of `talk` as it is set up now.
fn side_of(hub: &Hub, talk: &BotConfig, side: &str) -> Result<BotConfig> {
    if let Some(member) = talk.remote(side) {
        return Ok(member.as_side());
    }
    let row = hub.store.bot(side)?.filter(|row| !row.deleted && talk.members.iter().any(|m| m == side));
    Ok(row.ok_or_else(|| anyhow!("no longer in the conversation"))?.config)
}

/// The turn `due` stood for never ran, so nobody waits for it.
fn never_ran(hub: &Hub, page: &str, due: &Due, begun: bool, error: &anyhow::Error) {
    if let Cause::Watchdog(stuck) = &due.why {
        watch::not_looked(hub, page, &due.side, &stuck.turn, Some(error));
    } else if let Some(looks) = due.why.looks().filter(|_| due.question.is_none()) {
        watch::went_nowhere(hub, page, &due.side, looks);
    }
    let end = End::failed(Reason::NotStarted, team::no_reply::not_started(format!("{error:#}")));
    comes_to_nothing(hub, page, &due.side, &due.why, due.question.as_deref(), begun, &end);
    panel::never_went(hub, page, &due.side, &due.words, Stands::Failed);
}

/// `side`'s turn on `page` for `why` says nothing more of `question`, which ends as `end` says, unless there were
/// reports to read, which may answer it ([`let_go`]).
pub(super) fn comes_to_nothing(
    hub: &Hub,
    page: &str,
    side: &str,
    why: &Cause,
    question: Option<&str>,
    begun: bool,
    end: &End,
) {
    let_go(hub, page, side, why, question, begun);
    if let Some(question) = question.filter(|_| why.reports().is_empty()) {
        ask::end(hub, question, end);
    }
}

/// `side` lets go of a turn it had on `page` for `why`, part of answering `question`: it never ran, was stopped or
/// failed. What it was to read goes to its home: the reports, unless they answer `question` ([`hand_home`]), and, where
/// it hadn't `begun`, the answers, whoever asked for them. A follow-up that hadn't begun is cancelled. Reports go
/// nowhere else once a message of the turn answered `question` with them.
pub(super) fn let_go(hub: &Hub, page: &str, side: &str, why: &Cause, question: Option<&str>, begun: bool) {
    match why {
        Cause::Report(reports) if begun && question.is_some_and(|id| was_answered(hub, id)) => {
            work::reported(hub, side, &work::unread(&hub.store, side, reports));
        }
        Cause::Report(reports) => hand_home(hub, side, page, question, &work::unread(&hub.store, side, reports)),
        Cause::Answers if !begun => home_with_answers(hub, page, side, question),
        Cause::FollowUp(id) if !begun => hub.routines.drop_group_follow_up(hub, id),
        Cause::Choice(answer) if !begun => cards::unread(hub, page, side, answer),
        // What its home hears of a look goes by the round ([`watch::unsaid`]).
        Cause::User
        | Cause::Question
        | Cause::Answers
        | Cause::FollowUp(_)
        | Cause::Choice(_)
        | Cause::Workflow(_)
        | Cause::Watchdog(_)
        | Cause::Background => {}
    }
}

/// Whether question `id` has its answer.
fn was_answered(hub: &Hub, id: &str) -> bool {
    hub.store.question(id).ok().flatten().is_some_and(|asked| asked.state == State::Answered)
}

/// Answers `side`'s fork on `page` won't read go to its chat as they came.
pub(super) fn home_with_answers(hub: &Hub, page: &str, side: &str, question: Option<&str>) {
    let open = ask::open_questions(hub);
    let unread = ask::to_read(&hub.rounds.locked(), &open, side, page, question);
    for question in unread.iter().filter(|q| !q.waits()) {
        conclusion::answer_home(hub, side, question);
    }
}

/// `reports` that no turn of `side`'s on `page` tells of end `question` as they came, when nothing else is left for it.
/// Else they go to `side`'s chat ([`group::work::hand_home`]). Only their own level holds them: no fork hands out work once it
/// read held words.
fn hand_home(hub: &Hub, side: &str, page: &str, question: Option<&str>, reports: &[Report]) {
    let came = came_to(reports).map(|came| End::of_work(&came, Levels::of_others(strictest(reports))));
    if let Some((question, end)) = question.zip(came)
        && ask::ends_with(hub, question, reports, &end)
    {
        // Once that is kept: a host that goes in between has them told again, not lost.
        work::reported(hub, side, reports);
        return;
    }
    group::work::hand_home(hub, side, page, reports);
    if let Some(question) = question {
        ask::work_over(hub, question, None);
    }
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
    let of = &mut turn.page;
    of.round = round.n;
    let rules = conversation::hold(hub, &talk, side);
    if of.cut_off {
        let cut = state.turn.as_ref().filter(|running| session && !running.cut);
        let cut = cut.ok_or_else(|| anyhow!(INTERRUPTED))?;
        if let Some(chain) = cut.follow_up {
            hub.routines.resume_follow_up(&chats::id(&page, side), chain);
        }
        turn.prompt = note(NoteKind::Restart, &opening::cut_off(&cut.why));
        of.about.clone_from(&cut.about);
        (of.depth, of.told) = (cut.depth, state.told.clone());
        (turn.asked.hops, turn.asked.hold, turn.shown) = (cut.hops, rules, state.read);
        hub.rounds.handles(&page, of.token, Handled::of(hub, &talk, side, &round, &Levels::default(), cut.depth));
        return Ok(Ready::Runs { afresh: false });
    }
    let afresh = state.turns == 0 && session;
    let open = hub.store.open_questions()?;
    let question = of.question.as_ref().and_then(|id| open.iter().find(|q| q.id == *id && q.waits()));
    let for_user = is_for_user(&of.why, question.is_some());
    let whole = afresh || !session || for_user && state.left_out;
    let until = of.reads_to(hub);
    let words = &of.words.clone();
    let told =
        opening::Told { talk: &talk, round: &round, me: &me, state: &state, question, words, for_user, whole, until };
    // What its question's words carry holds this round too: those said there are in its own levels.
    let mut brings =
        question.filter(|q| q.round != round.n || q.place() != page).map(|q| q.asked.clone()).unwrap_or_default();
    let (lead, hops, hold) = match &mut of.why {
        Cause::User => {
            // Its newest words say who else answers.
            let panel = of.words.last().and_then(|words| round.panel(words));
            (opening::Lead::User(panel), 0, Hold::FREE)
        }
        Cause::Question => {
            let Some(question) = question else {
                analytics::capture(hub, Event::BotRequestStoppedStarting, serde_json::Map::new());
                return Ok(Ready::Over);
            };
            of.own_row = conversation::is_group(&talk) || work::asks::is_under_own_row(hub, &question.asker, side);
            of.depth = question.depth;
            (opening::Lead::Asked(question), question.hops, Hold::FREE)
        }
        Cause::Answers => {
            let read = ask::to_read(&hub.rounds.locked(), &open, side, &page, of.question.as_deref());
            if read.is_empty() {
                return Ok(Ready::Over);
            }
            of.reads = read.iter().map(|q| q.id.clone()).collect();
            of.depth = read.iter().filter(|q| q.page == page).map(|q| q.depth).max().unwrap_or(1);
            let replies: Vec<BotReply> = read.iter().map(|q| BotReply::of(hub, q, side)).collect();
            let hops = replies.iter().map(BotReply::hops).max().unwrap_or(0);
            of.own_row = replies.iter().any(BotReply::is_under_own_row);
            let hold = replies.iter().fold(Hold::FREE, |hold, reply| hold.joined(reply.hold().of_answer()));
            for (question, reply) in read.iter().zip(&replies) {
                brings.join(&ask::brings(question, reply, &page));
            }
            of.about = read.first().and_then(|q| of_answer(q, &round));
            if question.is_none() {
                of.owed = asked_at_home(&read, &replies, hops);
            }
            (opening::Lead::Answers { replies, question }, hops, hold)
        }
        Cause::Workflow(run) => {
            let Some(prompt) = crate::workflows::results::prompt(hub, run, side)? else { return Ok(Ready::Over) };
            of.about = Some(format!("workflow-{run}"));
            brings.join(&Levels::of_others(Access::Ask));
            (opening::Lead::Work { prompt, question: None }, 0, Hold::FREE)
        }
        Cause::Report(reports) => {
            *reports = work::unread(&hub.store, side, reports);
            if reports.is_empty() {
                return Ok(Ready::Over);
            }
            of.late = question.is_none();
            let hops = reports.iter().map(|r| r.hops).max().unwrap_or(0);
            brings.join(&Levels::of_others(strictest(reports)));
            of.reported = reports.last().map(Reported::of);
            of.about = reports.last().and_then(|report| of_report(hub, side, report, &page));
            (opening::Lead::Work { prompt: work::report_prompt(reports), question }, hops, Hold::FREE)
        }
        Cause::FollowUp(id) => {
            let Some(begun) = hub.routines.read_follow_up(id) else { return Ok(Ready::Over) };
            hub.routines.resume_follow_up(&chats::id(&page, side), begun.chain);
            (opening::Lead::Work { prompt: begun.prompt, question }, begun.hops, Hold::FREE)
        }
        Cause::Choice(answer) => {
            let Some((prompt, card)) = cards::told(hub, &me, answer) else { return Ok(Ready::Over) };
            of.late = question.is_none();
            brings.join(&card);
            (opening::Lead::Choice { answer, prompt, question }, question.map_or(0, |q| q.hops), Hold::FREE)
        }
        Cause::Watchdog(stuck) => {
            let Some(prompt) = work::look_prompt(hub, side, stuck) else {
                watch::not_looked(hub, &page, side, &stuck.turn, None);
                return Ok(Ready::Over);
            };
            of.about = watch::about(hub, side, stuck);
            (opening::Lead::Work { prompt, question: None }, stuck.hops, Hold::FREE)
        }
        Cause::Background => {
            // What it was for is over already.
            if of.question.is_some() && question.is_none() {
                return Ok(Ready::Over);
            }
            of.about = state.turn.as_ref().and_then(|left| left.about.clone());
            let hops = question.map_or(0, |question| question.hops).max(turn.asked.hops);
            (opening::Lead::Work { prompt: opening::rested(), question }, hops, Hold::FREE)
        }
    };
    let row = if of.own_row { conversation::own_row(hub) } else { Access::Allow };
    let hold = rules.joined(hold).joined(Hold::FREE.with_row(row));
    let said = opening::said(hub, &told, &lead, hold, brings)?;
    of.reads(hub, &told, said.brings, said.left_out);
    of.told = said.told;
    turn.asked.lead = Some(said.lead);
    turn.asked.hops = hops;
    turn.asked.hold = said.hold;
    turn.prompt = said.prompt;
    turn.shown = said.shown;
    turn.fresh = said.whole;
    if for_user {
        turn.answers = said.answers;
    }
    Ok(Ready::Runs { afresh })
}

/// Whether a turn for `why`, part of answering a question or not (`answers`), is for the user alone: they wrote there, or
/// chose on a card that was set for nobody else.
pub(super) fn is_for_user(why: &Cause, answers: bool) -> bool {
    *why == Cause::User || matches!(why, Cause::Choice(_)) && !answers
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
    let of = Some(&mut turn.page).filter(|of| !of.cut_off).ok_or_else(|| anyhow!(INTERRUPTED))?;
    let me = side_of(hub, &talk, side)?;
    let round = open_round(hub, &page)?;
    let state = round.side(side);
    let question = of.question.as_ref().map(|id| hub.store.question(id)).transpose()?.flatten();
    let question = question.as_ref().filter(|q| q.waits());
    let for_user = is_for_user(&of.why, question.is_some());
    let until = of.reads_to(hub);
    let words = &of.words.clone();
    let told = opening::Told {
        talk: &talk,
        round: &round,
        me: &me,
        state: &state,
        question,
        words,
        for_user,
        whole: true,
        until,
    };
    let lead = turn.asked.lead.clone().unwrap_or_default();
    let said = opening::said(hub, &told, &opening::Lead::Made(lead), turn.asked.hold, of.brings.clone())?;
    of.reads(hub, &told, said.brings, said.left_out);
    of.told = said.told;
    turn.prompt = said.prompt;
    turn.shown = said.shown;
    turn.asked.hold = said.hold;
    turn.fresh = true;
    Ok(())
}

/// The agent of `side`'s fork has the prompt of `turn`: the round says who speaks, held from now on to what that reads,
/// its question is taken up and the answers it reads are heard, all in one write. Another agent that stands in takes the
/// same turn on, in a new session that may have read more of the page: the round is held to that too.
pub fn started(hub: &Hub, turn: &mut GroupTurn, side: &str) {
    let (page, shown, hops, fresh) = (turn.lane.chat.clone(), turn.shown, turn.asked.hops, turn.fresh);
    let of = &mut turn.page;
    let again = std::mem::replace(&mut of.begun, true);
    let chain = || hub.routines.follow_up_chain(&chats::id(&page, side));
    let running = (!again).then(|| Running {
        cut: of.cut_off,
        follow_up: matches!(of.why, Cause::FollowUp(_)).then(chain).flatten(),
        about: of.about.clone(),
        words: of.words.clone(),
        depth: of.depth,
        // The next host has it answer nothing that was over before.
        ..Running::of(of.why.clone(), of.question.clone().filter(|_| !of.late), hops)
    });
    let (owed, reported) = (of.owed.take(), of.reported.take());
    let pages = hub.rounds.locked();
    let saved = hub.change_rounds(|c| {
        c.side(&page, of.round, side, |round, state| {
            round.levels.join(&of.brings);
            state.left_out = of.left_out || state.left_out && !fresh;
            state.told.clone_from(&of.told);
        })?;
        let Some(running) = running else { return Ok(()) };
        c.side(&page, of.round, side, |round, state| {
            state.own_row |= of.own_row;
            state.turns += u32::from(!of.cut_off);
            state.read = state.read.max(shown);
            state.opened = true;
            state.turn = Some(running);
            // One that goes on after a restart is the same turn.
            state.handed_on &= of.cut_off;
            state.looks_go_on(&of.reads);
            if let Some((answers, said)) = owed {
                let about = of.about.clone().unwrap_or_else(|| of_round(&page, round.n));
                state.owe(round.n, about, &answers, said);
            }
            if reported.is_some() {
                state.reported = reported;
            }
            if let Cause::Choice(answer) = &of.why {
                state.chosen.retain(|unread| unread != answer);
            }
        })?;
        let asked = of.question.as_ref().filter(|_| of.why == Cause::Question);
        if let Some(mut question) = asked.map(|id| c.question(id)).transpose()?.flatten().filter(Question::waits) {
            question.begun = true;
            question.lead = None;
            c.save(&question)?;
        }
        for id in &of.reads {
            if let Some(mut question) = c.question(id)? {
                ask::hear(&mut question);
                c.save(&question)?;
            }
        }
        Ok(())
    });
    drop(pages);
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't note a side's turn began", error: &error, page);
    }
    if again {
        return;
    }
    // Once its round says so: whenever the host stops, one of the two has it still.
    match &of.why {
        Cause::FollowUp(id) => hub.routines.follow_up_began(hub, id),
        Cause::Choice(answer) => cards::read(hub, side, answer),
        _ => {}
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
    let (of, page) = (&turn.page, &turn.lane.chat);
    // What came into its round meanwhile counts too, whether its agent read it or not.
    let heard = Heard::on(hub, page, side);
    let reports = work::unread(&hub.store, side, of.why.reports());

    let mut pages = hub.rounds.locked();
    let over = pages.all.get_mut(page).map(|state| state.turn_over(side, turn, result, left));
    let (runs, waited) = over.unwrap_or_default();
    let open = ask::open_questions(hub);
    let question = of.question.as_ref().and_then(|id| open.iter().find(|q| q.id == *id && q.waits()));
    let fate = question.map(|question| {
        let held = heard.besides(question);
        let said = Outcome { result, reports: &reports, begun: of.begun, held };
        said.fate(hub, &pages, &open, question)
    });
    let line = question.zip(fate.as_ref()).and_then(|(question, fate)| match fate {
        Fate::Over(end) => end.line(hub, question),
        Fate::Waits | Fate::UnderWay => None,
    });
    let said = result.as_ref().ok().and_then(Option::clone).map(|text| conclusion::outward(&text));
    // Whoever asked for the work hears what came of it, also from a message of this turn's that answered them; else its
    // home does as the round ends, unless this turn handed it something on.
    let its_own = of.question.as_deref().filter(|_| !of.late);
    let answered = question.is_none() && its_own.is_some_and(|id| was_answered(hub, id));
    let owed: Vec<(String, Said, Reported)> = reports
        .iter()
        .filter(|_| question.is_none() && !answered)
        .filter_map(|report| {
            let about = of_report(hub, side, report, page).unwrap_or_else(|| of_round(page, of.round));
            let said = Said::of(came(std::slice::from_ref(report)), report.access(), turn.asked.hops)?;
            Some((about, said, Reported::of(report)))
        })
        .collect();
    let (mut told, mut has_looks) = (result.is_ok(), false);
    let talk = conversation::get(&hub.store, page);
    let in_group = talk.as_ref().is_some_and(conversation::is_group);
    let there: Vec<String> = talk.iter().flat_map(BotConfig::sides).cloned().collect();
    let stands = stands(hub, side, turn, result, &open, left);
    let speaks = said.is_some() || of.reacted;
    let mut seated = Seated::default();
    let saved = hub.change_rounds(|c| {
        c.side(page, of.round, side, |round, state| {
            told &= question.is_some() || answered || round.state == RoundState::Open;
            told |= question.is_none() && state.handed_on;
            state.turn = runs;
            round.replies += u32::from(said.is_some());
            if speaks {
                round.spoke = Some(side.to_owned());
            }
            let looks = of.why.looks().filter(|_| of.question.is_none());
            if let Some(looks) = looks {
                state.looked(looks, &watch::look_of(result, of.passed, turn));
            }
            state.looks_rest(looks, left, result.is_ok());
            seated = round.seat(side, &of.words, stands, &there);
            has_looks = !state.watches.is_empty();
            // Told in a group, a report was read by the user: no home is owed it.
            if told && !state.handed_on && !in_group {
                for (about, said, report) in owed {
                    state.owe_report(round.n, about, said, report);
                }
            }
        })?;
        panel::quiet(c, page, &seated)?;
        // What an earlier turn left running ended during this one, whose words are the last on it.
        let waited = waited.as_ref().map(|id| c.question(id)).transpose()?.flatten().filter(Question::waits);
        if let Some((mut waited, said)) = waited.zip(said.as_ref()) {
            let held = heard.besides(&waited);
            waited.under_way.get_or_insert_default().say(said.clone(), held);
            c.save(&waited)?;
        }
        let Some((question, fate)) = question.zip(fate.as_ref()) else { return Ok(None) };
        let Some(mut question) = c.question(&question.id)?.filter(Question::waits) else { return Ok(None) };
        match fate {
            Fate::Over(end) => ask::finish(c, &mut question, end, line.as_ref())?,
            Fate::Waits | Fate::UnderWay => {
                let held = heard.besides(&question);
                let so_far = question.under_way.get_or_insert_default();
                if let Some(said) = &said {
                    so_far.say(said.clone(), held);
                }
                c.save(&question)?;
            }
        }
        Ok(Some(question))
    });
    panel::goes_on(hub, &mut pages, page, &seated);
    // A card it put up had its alert.
    if (in_group || matches!(of.why, Cause::User | Cause::Choice(_) | Cause::Background) && question.is_none())
        && !cards::is_up(hub, page, side)
        && let Some(text) = &said
    {
        let state = pages.page(page);
        // What the user hears first of a group's talk says how loud its last words arrive.
        let source = state.reply.take().filter(|_| in_group).map_or_else(|| news_of(&of.why, in_group), |r| r.source);
        state.reply = Some(settle::Reply { side: side.to_owned(), text: text.clone(), source });
    }
    let alert = pages
        .all
        .get_mut(page)
        .filter(|state| if in_group { !state.running } else { !state.due.iter().any(|due| due.why == Cause::User) });
    let alert = alert.and_then(|state| state.reply.take());
    go(hub, &mut pages, page);
    drop(pages);

    match saved {
        Ok(Some(question)) if !question.waits() => {
            // With the reports, as the turn told of them or, where it couldn't, as they came.
            told |= !reports.is_empty();
            ask::over(hub, &question);
        }
        Ok(_) => {}
        Err(error) => {
            told = false;
            crate::analytics::errors::host_error!(hub, "couldn't note how a side's turn ended", error: &error, page);
        }
    }
    if matches!(of.why, Cause::FollowUp(_)) {
        hub.routines.end_follow_up(&chats::id(page, side));
    }
    if told {
        work::reported(hub, side, &reports);
    } else {
        // It couldn't read them, or a Stop closed its round first.
        let_go(hub, page, side, &of.why, its_own, of.begun || of.cut_off);
    }
    // With its reports read: the user may have stopped the work it waits for since.
    let under_way = of.question.as_ref().filter(|_| matches!(fate, Some(Fate::UnderWay)));
    for question in waited.iter().chain(under_way) {
        ask::work_over(hub, question, None);
    }
    if let Some(reply) = alert {
        settle::alert(hub, page, &reply);
    }
    if let Some((talk, text)) = talk.as_ref().zip(said.as_ref())
        && asked_there(&open, page, side).next().is_none()
        && panel::strays(hub, talk, side, text)
    {
        analytics::capture(hub, Event::StrayMention, serde_json::Map::new());
    }
    // It said nothing of its work: the group still sees how that ended.
    if in_group && told && said.is_none() {
        group::work::passed(hub, side, page, &reports);
    }
    if has_looks {
        watch::over(hub, page, side);
    }
    // One its agent began by itself has nobody else to look whether it was the last.
    settle::settle(hub, page);
}

/// What `side` asked from `page` that is still to be answered, or read.
fn asked_there<'a>(open: &'a [Question], page: &'a str, side: &'a str) -> impl Iterator<Item = &'a Question> {
    let there = move |q: &&Question| q.from.as_ref().is_some_and(|from| from.page == page);
    open.iter().filter(move |q| q.back.home() == Some(side)).filter(there)
}

/// What `side`'s `turn` made of the user's messages it was to answer: what it said, posted, started or asked from there
/// is an answer, and so is a reaction.
fn stands(
    hub: &Hub,
    side: &str,
    turn: &GroupTurn,
    result: &Result<Option<String>>,
    open: &[Question],
    left: bool,
) -> Stands {
    let page = &turn.lane.chat;
    match result {
        Err(_) => Stands::Failed,
        Ok(Some(_)) => Stands::Answered,
        Ok(None) => {
            let posted = || hub.store.posted_after(page, side, turn.shown).unwrap_or(false);
            // Not what an earlier turn asked, which says nothing of these words.
            let since = |q: &Question| hub.store.entry(&q.entry).is_some_and(|asked| asked.seq > turn.shown);
            let at_work = left || turn.page.reacted || asked_there(open, page, side).any(since) || posted();
            if at_work { Stands::Answered } else { Stands::Passed }
        }
    }
}

/// How loud the words of a turn for `why` arrive.
const fn news_of(why: &Cause, in_group: bool) -> AlertSource {
    match why {
        Cause::Report(_) if in_group => AlertSource::Report,
        Cause::FollowUp(_) if in_group => AlertSource::Unprompted,
        _ => AlertSource::Reply,
    }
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
        let of = &turn.page;
        self.speaking.retain(|s| s.token != of.token);
        // One the last host left may end before the page gets to it: nothing is due of its question then.
        let its_own = |due: &&mut Due| matches!(due.left, Some(Left::Running(token, _)) if token == of.token);
        if let Some(due) = self.due.iter_mut().find(its_own) {
            due.question = None;
        }
        if left {
            // It is part of the turn that left it, however many come while it runs, and as far into its chain as any of
            // them was.
            let mine = || Busy { question: of.question.clone(), hops: 0 };
            let busy = self.busy.entry(side.to_owned()).or_insert_with(mine);
            busy.hops = busy.hops.max(turn.asked.hops);
            let left = Running::of(Cause::Background, busy.question.clone(), busy.hops);
            return (Some(Running { about: of.about.clone(), ..left }), None);
        }
        let Some(mut busy) = self.busy.remove(side) else { return (None, None) };
        if result.is_err() {
            // Nobody said what came of it.
            busy.hops = busy.hops.max(turn.asked.hops);
            self.add(Due::rested(side, busy));
            return (None, None);
        }
        (None, busy.question.filter(|question| of.question.as_ref() != Some(question)))
    }
}

/// `side`'s agent on `page` begins a turn by itself, mostly about what it left running there, which the turn then is
/// for. None unless a round is open there in which that session had a turn: nobody waits for what it says.
pub fn own_turn(hub: &Hub, page: &str, side: &str) -> Option<GroupTurn> {
    let talk = conversation::get(&hub.store, page)?;
    let mut turn = {
        let mut pages = hub.rounds.locked();
        let round = hub.store.open_round(page).ok().flatten().filter(|round| round.side(side).turns > 0)?;
        pages.turns += 1;
        let token = pages.turns;
        let state = pages.page(page);
        let Busy { question, hops } = state.busy.remove(side).unwrap_or_default();
        // Also where nobody knew of anything left running.
        let hops = hops.max(hub.team.last_hops(&chats::id(page, side)));
        let handles = Some(Handled::of(hub, &talk, side, &round, &Levels::default(), 1));
        state.speaking.push(Speaking {
            token,
            side: side.to_owned(),
            question: question.clone(),
            apart: false,
            handles,
            stop: None,
        });
        let about = round.side(side).turn.and_then(|left| left.about);
        let told = round.side(side).told;
        let turn = Turn { round: round.n, about, told, ..Turn::new(Cause::Background, question, token) };
        let mut turn = turn.on(page, hops).0;
        turn.shown = round.side(side).read;
        // Its agent needs no prompt for it; another that takes it over does.
        turn.asked.lead = Some(opening::rested());
        turn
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
        state.add(Due::rested(side, busy));
        go(hub, &mut pages, page);
    }
}

/// The home's record that how `question` ended is of, where a turn in `round` reads it: that of the round it was asked
/// in on this page. None when that is `round`'s own.
fn of_answer(question: &Question, round: &Round) -> Option<String> {
    let asked_in = question.asked_in(&round.page).filter(|n| *n != round.n)?;
    Some(of_round(&round.page, asked_in))
}

/// The record that `report` is of in the home of `side`, which reads it on `page`: that of the work, which the home
/// handed out itself, else that of the round it was asked for in. None when that is the one that is open.
fn of_report(hub: &Hub, side: &str, report: &Report, page: &str) -> Option<String> {
    let work = of_work(&report.task);
    if hub.store.record(side, &work).ok().flatten().is_some() {
        return Some(work);
    }
    let question = hub.store.question(report.question()?).ok().flatten()?;
    (question.page == page).then(|| of_round(page, question.round))
}

/// What the home asked itself, or its fork asked on for it, of `read` with `replies`, which it hears whether its fork
/// hands it on or not: what its own thread said as it came, another answer with what it answers. Before
/// that, which questions of `read` ended.
fn asked_at_home(read: &[Question], replies: &[BotReply], hops: u8) -> Option<(Vec<String>, Said)> {
    let (mut ended, mut answers, mut level) = (Vec::new(), Vec::new(), Access::Allow);
    for (question, reply) in read.iter().zip(replies).filter(|(question, _)| !question.waits()) {
        ended.push(question.id.clone());
        if question.via == Via::OwnThread {
            answers.push(reply.original().to_owned());
        } else if question.for_home != ForHome::No {
            answers.push(reply.words());
        } else {
            continue;
        }
        level = stricter(level, ask::told_at(question, reply));
    }
    Some((ended, Said::of(answers.join("\n\n"), level, hops)?))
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
fn strictest(reports: &[Report]) -> Access {
    reports.iter().map(Report::access).fold(Access::Allow, stricter)
}

/// What a side's turn came to.
struct Outcome<'a> {
    result: &'a Result<Option<String>>,
    /// The reports it was to read.
    reports: &'a [Report],
    begun: bool,
    /// What others than whoever asked had said on the way to it ([`Question::held`]): an error may repeat it too.
    held: Levels,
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
        match pages.coming(hub, open, question, self.reports) {
            Coming::Turn => return Fate::Waits,
            Coming::Work => return Fate::UnderWay,
            Coming::Nothing => {}
        }
        Fate::Over(match (text, original) {
            (Some(text), _) => End::Answered { text, held: self.held.clone(), shown: true },
            // Its round has the reports' level only once the turn that read them began.
            (None, Some(outcome)) => {
                let reports = Levels::of_others(strictest(self.reports));
                End::of_work(&outcome, self.held.clone().with(&reports))
            }
            (None, None) => End::said_last(question),
        })
    }

    fn failed(&self, error: &anyhow::Error) -> End {
        let why = format!("{error:#}");
        if why == INTERRUPTED {
            End::failed(Reason::Restart, INTERRUPTED)
        } else if self.begun {
            End::unfinished(&why, self.held.clone())
        } else {
            End::failed(Reason::NotStarted, team::no_reply::not_started(why))
        }
    }
}

/// The turn this host took over from the last one's shim, for `side`'s fork on `page`: its end reaches the page as any
/// turn's does. None when that page has no such turn any more, or took up without it already.
pub fn taken_over(hub: &Hub, page: &str, side: &str) -> Option<GroupTurn> {
    let talk = conversation::get(&hub.store, page)?;
    let mut pages = hub.rounds.locked();
    let round = hub.store.open_round(page).ok().flatten().filter(|_| pages.held)?;
    let state = round.side(side);
    let running = state.turn?;
    pages.turns += 1;
    let token = pages.turns;
    let due = Due::again(side, &running, &round);
    let turn = Turn {
        round: round.n,
        begun: true,
        about: running.about.clone(),
        depth: running.depth,
        told: state.told.clone(),
        ..Turn::of(&due, token, false)
    };
    let (turn, ends) = turn.on(page, running.hops);
    let on = pages.page(page);
    on.has_read(side, &running.why);
    let handles = Some(Handled::of(hub, &talk, side, &round, &Levels::default(), running.depth));
    on.speaking.push(Speaking {
        token,
        side: side.to_owned(),
        question: running.question.clone(),
        apart: due.apart.is_some(),
        handles,
        stop: None,
    });
    // It has the floor already: whatever else is due waits for it.
    on.due.push_front(Due { left: Some(Left::Running(token, ends)), ..due });
    drop(pages);
    if let Some(chain) = running.follow_up {
        hub.routines.resume_follow_up(&chats::id(page, side), chain);
    }
    Some(GroupTurn { shown: state.read, ..turn })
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
