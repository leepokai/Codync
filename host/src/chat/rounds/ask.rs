//! Asking somebody on a page, and what becomes of it. A question waits until its recipient answers, passes or can't
//! ([`End`]), however many turns, further questions or tasks that takes, and whoever asked hears it once
//! ([`tell`]), where they asked: a side's fork, once nothing else it asked for the same thing is still to come; a
//! bot's chat, a thread or somebody outside, as it ends.

use super::{Due, Pages, Why, go, opened_by, settle};
use crate::access::Level;
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::group::chats;
use crate::chat::team::conversation::{self, Side};
use crate::chat::team::{self, BotReply, Hold};
use crate::chat::work::{self, thread_reply};
use crate::hub::Hub;
use crate::store::rounds::{Back, Change, Lead, Letter, Place, Question, Reason, RoundState, State, UnderWay, Via};
use crate::store::{BotConfig, EntryKind, Lane, Put, now_ms};
use anyhow::{Result, anyhow, bail, ensure};
use codync_network::Access;
use serde_json::{Value, json};

/// Something to ask on a page.
pub struct Ask<'a> {
    pub id: &'a str,
    pub page: &'a str,
    pub from: Side<'a>,
    pub to: Side<'a>,
    /// What whoever asks calls the recipient.
    pub name: &'a str,
    pub text: &'a str,
    pub via: Via,
    pub lead: Option<Lead>,
    pub back: Back,
    /// The page it is asked from, whose fork there reads the answer; none: the asker's home, or somebody outside.
    pub place: Option<&'a str>,
    /// The question the turn that asks is answering.
    pub serves: Option<String>,
    pub hops: u8,
    /// The level its words carry.
    pub level: Access,
    /// The thread whose task waits for the answer.
    pub waiter: Option<String>,
    /// The recipient isn't one of this computer's bots or threads: a letter carries it.
    pub letter: Option<Letter>,
    /// How many of the asker's bot may wait to start, where the user set a limit.
    pub cap: Option<usize>,
}

/// Asks `ask` on its page, in the round that is open there or a new one: its message, a capsule in each side's chat or
/// thread, and the recipient's turn, unless a letter carries it.
pub fn ask(hub: &Hub, ask: &Ask<'_>) -> Result<Question> {
    let mut data = json!({"text": ask.text, "final": true, "author": ask.from.id()});
    if ask.level.is_ceiling() {
        work::level::stamp(&mut data, ask.level);
    }
    thread_reply::sign(hub, ask.from.id(), &mut data);
    if let Back::Thread(asker) = &ask.back {
        data[work::peer::FROM] = serde_json::to_value(asker)?;
    }
    let capsules = conversation::capsules(hub, ask);
    let level = Level::of(ask.level);

    let mut pages = hub.rounds.locked();
    // The id of a letter from another computer is that computer's choice.
    ensure!(hub.store.question(ask.id)?.is_none(), "that request was already taken");
    let open = hub.store.open_questions()?;
    if let (Some(cap), Some(bot)) = (ask.cap, ask.back.bot())
        && waiting_of(&open, bot) >= cap
    {
        return Err(team::Full(cap).into());
    }
    let (question, round) = hub.change_rounds(|c| {
        let (round, opened) = c.join(ask.page, ask.from.id(), level, c.last_seq(ask.page)?)?;
        let entry = c.add(&Lane::main(ask.page), EntryKind::Agent, c.max_turn(ask.page)? + 1, &data)?;
        let mut links = Vec::new();
        for capsule in &capsules {
            // The recipient's opens its next turn.
            let turn = c.max_turn(&capsule.chat)? + i64::from(capsule.opens_turn);
            links.push(c.add(&Lane::main(&capsule.chat), EntryKind::Notice, turn, &capsule.data)?);
        }
        let from = match ask.place {
            Some(page) if page == ask.page => Some(Place { page: page.to_owned(), round: round.n }),
            Some(page) => c.open_round(page)?.map(|r| Place { page: r.page, round: r.n }),
            None => None,
        };
        // A thread waits for the newest question it asked its bot; an earlier one's answer still reaches it.
        if ask.via == Via::AskChat {
            for mut earlier in c.open_questions()? {
                if earlier.via == Via::AskChat && earlier.waiter.is_some() && earlier.waiter == ask.waiter {
                    earlier.waiter = None;
                    c.save(&earlier)?;
                }
            }
        }
        let question = Question {
            id: ask.id.to_owned(),
            page: ask.page.to_owned(),
            round: round.n,
            entry,
            asker: ask.from.id().to_owned(),
            from,
            for_home: false,
            recipient: ask.to.id().to_owned(),
            name: ask.name.to_owned(),
            state: State::Waiting,
            reason: None,
            detail: None,
            serves: ask.serves.clone(),
            via: ask.via,
            lead: ask.lead.clone(),
            back: ask.back.clone(),
            hops: ask.hops,
            links,
            waiter: ask.waiter.clone(),
            begun: false,
            // A session reads its mail by itself, and the call that asked says so.
            under_way: ask
                .letter
                .as_ref()
                .and_then(|l| l.session.as_ref())
                .map(|_| UnderWay { told: true, ..UnderWay::default() }),
            answer: None,
            held: Level::Allow,
            heard: false,
            letter: ask.letter.clone(),
            asked_at: now_ms(),
            ended_at: None,
        };
        c.save(&question)?;
        Ok((question, opened.then_some(round)))
    })?;
    if question.letter.is_none() {
        let due = Due::new(&question.recipient, Why::Question, Some(question.id.clone()));
        pages.page(ask.page).add(due);
        go(hub, &mut pages, ask.page);
    }
    drop(pages);
    if let Some(round) = round {
        opened_by(hub, &round, crate::store::rounds::Cause::Question);
    }
    Ok(question)
}

/// How many of `bot`'s questions wait for a bot here to take them up.
fn waiting_of(open: &[Question], bot: &str) -> usize {
    open.iter().filter(|q| q.waits() && !q.begun && q.letter.is_none() && q.back.bot() == Some(bot)).count()
}

/// [`waiting_of`], as the store has it now.
#[cfg(test)]
pub fn count_waiting(hub: &Hub, bot: &str) -> usize {
    waiting_of(&hub.store.open_questions().expect("read"), bot)
}

/// How a question ends.
#[derive(Clone, Debug)]
pub enum End {
    /// `shown`: its page says the words already. `held`: the level of the turn, or the rule, they came at.
    Answered {
        text: String,
        held: Access,
        shown: bool,
    },
    /// Its recipient had nothing to add.
    Passed,
    Failed {
        why: String,
        reason: Reason,
    },
}

impl End {
    pub fn failed(reason: Reason, why: impl std::fmt::Display) -> Self {
        Self::Failed { why: why.to_string(), reason }
    }

    /// Somebody ended `question` on purpose: what that leaves of it.
    pub fn cut(question: &Question, reason: Reason) -> Self {
        Self::failed(
            reason,
            if question.begun {
                "Recipient stopped. Partial work may have happened."
            } else {
                "Cancelled before execution."
            },
        )
    }

    /// What `question` comes to when nothing more is said for it: what its recipient said last, which its page has, or
    /// that it had nothing to add.
    pub(super) fn said_last(question: &Question) -> Self {
        let last = question.under_way.as_ref().and_then(|u| Some((u.said.clone()?, u.held)));
        last.map_or(Self::Passed, |(text, held)| Self::Answered { text, held: held.ceiling(), shown: true })
    }

    /// What work handed out for a question answers it with, no turn having said anything of it: its report's words, at
    /// their level, or why it didn't finish.
    pub(super) fn of_work(outcome: &std::result::Result<String, String>, held: Access) -> Self {
        match outcome {
            Ok(text) => Self::Answered { text: text.clone(), held, shown: false },
            Err(why) => Self::failed(Reason::Error, team::no_reply::did_not_finish(why)),
        }
    }

    /// What the page shows of it on `question`: the recipient's words, or why there are none.
    pub(super) fn line(&self, hub: &Hub, question: &Question) -> Option<(EntryKind, Value)> {
        match self {
            Self::Answered { text, held, shown: false } => {
                let mut data = json!({"text": text, "final": true, "author": question.recipient});
                thread_reply::sign(hub, &question.recipient, &mut data);
                // Whoever reads it there later is held as the turn it came from was.
                if held.is_ceiling() {
                    work::level::stamp(&mut data, *held);
                }
                Some((EntryKind::Agent, data))
            }
            Self::Failed { why, .. } => Some((EntryKind::Notice, json!({"text": why, "style": "error"}))),
            Self::Answered { .. } | Self::Passed => None,
        }
    }
}

/// Writes that `question` ended as `end` says, with its `line` on the page.
pub(super) fn finish(
    c: &mut Change<'_>,
    question: &mut Question,
    end: &End,
    line: Option<&(EntryKind, Value)>,
) -> Result<()> {
    question.ended_at = Some(now_ms());
    question.lead = None;
    match end {
        End::Answered { text, held, .. } => {
            question.state = State::Answered;
            question.answer = Some(codync_agent::acp::truncate(text, team::MAX_MESSAGE_BYTES));
            question.held = Level::of(*held);
        }
        End::Passed => question.state = State::Passed,
        End::Failed { why, reason } => {
            question.state = State::Failed;
            question.reason = Some(*reason);
            question.detail = Some(why.clone());
        }
    }
    if let Some((kind, data)) = line {
        c.add(&Lane::main(&question.page), *kind, c.max_turn(&question.page)?, data)?;
    }
    c.save(question)
}

/// Ends question `id` as `end` says, unless it ended already, and whoever asked hears so. Whether it ended here.
pub fn end(hub: &Hub, id: &str, end: &End) -> bool {
    end_after(hub, id, end, 0)
}

/// [`end`], with its chain at least `hops` handoffs long by now.
pub(crate) fn end_after(hub: &Hub, id: &str, end: &End, hops: u8) -> bool {
    let ended = {
        let _pages = hub.rounds.locked();
        close(hub, id, end, |question| question.hops = question.hops.max(hops))
    };
    let Some(question) = ended else { return false };
    over(hub, &question);
    settle::settle(hub, &question.page);
    true
}

/// The letter that carries question `id` couldn't go, as the call that asked says: it ends, and nobody is told again.
pub(crate) fn refused(hub: &Hub, id: &str, why: &anyhow::Error) {
    let end = End::failed(Reason::Refused, format!("{why:#}"));
    let ended = {
        let _pages = hub.rounds.locked();
        close(hub, id, &end, |question| question.heard = true)
    };
    let Some(question) = ended else { return };
    count(hub, &question);
    settle::settle(hub, &question.page);
}

/// Writes that question `id` ended as `end` says, and what `also` changes of it, under the pages' lock. None when it
/// ended already.
fn close(hub: &Hub, id: &str, end: &End, also: impl FnOnce(&mut Question)) -> Option<Question> {
    let question = match hub.store.question(id) {
        Ok(question) => question.filter(Question::waits)?,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read a question");
            return None;
        }
    };
    let line = end.line(hub, &question);
    let mut ended = question;
    also(&mut ended);
    let saved = hub.change_rounds(|c| finish(c, &mut ended, end, line.as_ref()));
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't end a question", error: &error, page = ended.page);
        return None;
    }
    Some(ended)
}

/// `question` just ended, written down: counts it and tells whoever asked. A letter that still waits for a computer
/// that is away doesn't go any more.
pub(super) fn over(hub: &Hub, question: &Question) {
    if question.reason == Some(Reason::Stopped) {
        team::remote::stopped(hub, question);
    }
    count(hub, question);
    tell(hub, question);
}

/// `question_ended`: how, why, and whether work was left behind it for a while.
fn count(hub: &Hub, question: &Question) {
    let properties = json!({
        "state": question.state.word(), "reason": question.reason.map(Reason::word),
        "underWay": question.under_way.is_some(),
    });
    analytics::capture(hub, Event::QuestionEnded, properties.as_object().cloned().unwrap_or_default());
}

/// Whoever asked `question` hears how it ended, or, from a page, that only work is left to wait for. A host going down
/// tells nobody: the next one does ([`super::restore`]).
pub(super) fn tell(hub: &Hub, question: &Question) {
    if hub.routines.stopping() {
        return;
    }
    match &question.back {
        Back::Bot { bot } => to_bot(hub, bot, question),
        // Only a fork, which could end its own part meanwhile, is told that something is under way.
        _ if question.waits() => {}
        Back::Thread(asker) => {
            let reply = BotReply::of(hub, question, &asker.bot_id);
            let (words, here) = (reply.words(), reply.is_from_here());
            // The page has the question and its answer, not that no answer comes.
            let message = (!reply.is_closed()).then_some(question.entry.as_str());
            let (hops, hold) = (reply.hops(), reply.hold());
            let answer = thread_reply::Answer { asked: &question.id, message, text: &words, hops, hold, here };
            let took = hub.me().is_some_and(|hub| thread_reply::answer(&hub, asker, &answer));
            // A sibling's answer is the thread's alone: one it can't take any more goes nowhere else.
            if took || question.via == Via::ToThread {
                heard(hub, std::slice::from_ref(&question.id), &[]);
            } else {
                to_bot(hub, &asker.bot_id, question);
            }
        }
        Back::Own { bot, task, .. } => {
            work::ask_chat::told(hub, bot, task, question);
            heard(hub, std::slice::from_ref(&question.id), &[]);
        }
        // Heard once its computer has the letter.
        Back::Computer { .. } => team::remote::answered(hub, question),
        Back::Mailbox { .. } => {
            team::assistant::question_answered(hub, question);
            heard(hub, std::slice::from_ref(&question.id), &[]);
        }
    }
}

/// `bot` asked `question`: its fork where it asked reads how that ended, or its chat. The chat is never held
/// (docs/features/conversations.md#the-private-chat-is-never-held): an answer from a side below Allow is read by its
/// fork on the question's own page instead, or, on a page of its thread's, comes home as a conclusion at that level.
fn to_bot(hub: &Hub, bot: &str, question: &Question) {
    let done = || heard(hub, std::slice::from_ref(&question.id), &[]);
    // A deleted bot has nobody to hear it; the page shows it.
    if hub.store.bot(bot).ok().flatten().is_none_or(|row| row.deleted) {
        return done();
    }
    let reply = BotReply::of(hub, question, bot);
    let from = question.from.as_ref().filter(|from| chats::member_of(hub, &from.page, bot));
    if let Some(from) = from {
        // The user stopped the talk it was asked in: the answer stays where it was given.
        let stopped = hub.store.round(&from.page, from.round).ok().flatten();
        if stopped.is_some_and(|round| round.state == RoundState::Stopped) {
            return done();
        }
        return to_fork(hub, bot, &from.page, question, reply.hold());
    }
    if question.waits() {
        return;
    }
    if reply.hold().access().is_ceiling() {
        if chats::member_of(hub, &question.page, bot) {
            to_fork(hub, bot, &question.page, question, reply.hold());
        } else if team::conclusion::answer_home(hub, bot, &question.page, &reply) {
            done();
        }
    } else if let Err(error) = hub.send_cmd(bot, Cmd::BotReply(reply)) {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't hand an answer to a bot's chat");
        done();
    }
}

/// `bot`'s fork on `page` gets a turn on what it asked there for the same thing as `question`, once none of that still
/// has somebody at work on it.
fn to_fork(hub: &Hub, bot: &str, page: &str, question: &Question, hold: Hold) {
    let mut pages = hub.rounds.locked();
    let asked = hub.change_rounds(|c| {
        let (round, opened) = c.join(page, &question.recipient, Level::of(hold.without_row()), c.last_seq(page)?)?;
        // Asked from the chat, which doesn't read it: from here on it was asked here, for that chat.
        if question.from.is_none()
            && let Some(mut kept) = c.question(&question.id)?
        {
            kept.from = Some(Place { page: page.to_owned(), round: round.n });
            kept.for_home = true;
            c.save(&kept)?;
        }
        Ok((c.open_questions()?, opened.then_some(round)))
    });
    let (open, round) = match asked {
        Ok(asked) => asked,
        Err(error) => {
            drop(pages);
            crate::analytics::errors::host_error!(hub, "couldn't bring an answer back", error: &error, page);
            return;
        }
    };
    if !asked_with(&open, bot, page, question.serves.as_deref()).any(|q| pages.live(&open, q)) {
        pages.page(page).add(Due::new(bot, Why::Answers, question.serves.clone()));
        go(hub, &mut pages, page);
    }
    drop(pages);
    if let Some(round) = round {
        opened_by(hub, &round, crate::store::rounds::Cause::Answers);
    }
}

/// What `bot`'s fork on `page` asked from there for `question`, and hasn't heard the end of.
fn asked_with<'a>(
    open: &'a [Question],
    bot: &'a str,
    page: &'a str,
    question: Option<&'a str>,
) -> impl Iterator<Item = &'a Question> {
    open.iter().filter(move |q| {
        matches!(&q.back, Back::Bot { bot: asked } if asked == bot)
            && q.from.as_ref().is_some_and(|from| from.page == page)
            && q.serves.as_deref() == question
    })
}

/// What `bot`'s fork on `page` asked for `question` that its next turn there reads: what ended, and what is under way
/// and it wasn't told of. None while somebody still has a turn to take for any of it.
pub(super) fn to_read(
    pages: &Pages,
    open: &[Question],
    bot: &str,
    page: &str,
    question: Option<&str>,
) -> Vec<Question> {
    if asked_with(open, bot, page, question).any(|q| pages.live(open, q)) {
        return Vec::new();
    }
    let news = |q: &&Question| if q.waits() { q.under_way.as_ref().is_some_and(|u| !u.told) } else { !q.heard };
    asked_with(open, bot, page, question).filter(news).cloned().collect()
}

/// Whoever asked `questions` has their answers, in the same write as `put` (the row that marks the turn that reads
/// them as running), so a host that dies leaves them told again or in a turn that resumes, never neither nor both.
pub fn heard(hub: &Hub, questions: &[String], put: &[Put]) {
    let saved = hub.change_rounds(|c| {
        for id in questions {
            if let Some(mut question) = c.question(id)?.filter(|q| !q.waits() && !q.heard) {
                hear(&mut question);
                c.save(&question)?;
            }
        }
        c.keep(&[], &[], put)
    });
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't note an answer was heard", error: &error);
    }
}

/// Whether whoever asked question `id` still has to read how it ended.
pub fn unheard(hub: &Hub, id: &str) -> bool {
    hub.store.question(id).ok().flatten().is_none_or(|question| !question.heard)
}

/// Whoever asked `question` read how it ended, or that it is under way.
pub(super) fn hear(question: &mut Question) {
    if question.waits() {
        question.under_way.get_or_insert_default().told = true;
    } else {
        question.heard = true;
        question.answer = None;
    }
}

/// A question that a message from the running turn of `chat`, a side's fork, answers.
pub(crate) struct Answering {
    question: Question,
    /// The message names it: it is answered now, whatever still runs for it.
    named: bool,
}

/// What a message from the running turn of `chat` to `to` answers: the question `reply_to` names, else, when `to` asked
/// it, the one its turn is on, or the only one open there. None: it is a question of its own.
pub(crate) fn answering(hub: &Hub, chat: &str, to: &str, reply_to: Option<&str>) -> Result<Option<Answering>> {
    let Some((page, side)) = conversation::at(hub, chat).zip(crate::store::group_chat_member(chat)) else {
        ensure!(reply_to.is_none(), "replyTo must be answered from its conversation");
        return Ok(None);
    };
    let named = match hub.network.recipient(to) {
        Ok(crate::network::Recipient::Here(id)) => id,
        Ok(crate::network::Recipient::There(target)) => hub.network.address_text(&target),
        Err(_) => to.to_owned(),
    };
    let peer = page.conversation.as_ref().and_then(|c| c.peer.as_ref());
    let asked_by = |q: &Question| match (&q.back, peer) {
        (Back::Computer { .. } | Back::Mailbox { .. } | Back::Thread(_), Some(peer)) => {
            [to, named.as_str()].iter().any(|n| *n == peer.id || *n == peer.name)
        }
        // A thread asks under its bot's address.
        (Back::Thread(asker), None) if q.via == Via::ToBot => named == asker.bot_id || named == q.asker,
        _ => named == q.asker,
    };
    let mut open: Vec<Question> = hub
        .store
        .open_questions()?
        .into_iter()
        .filter(|q| q.waits() && q.page == page.id && q.recipient == side && q.via != Via::AskChat && asked_by(q))
        .collect();
    if let Some(id) = reply_to {
        let at = open.iter().position(|q| q.id == id);
        let at = at.ok_or_else(|| anyhow!("no open request {id} from that recipient in this conversation"))?;
        return Ok(Some(Answering { question: open.swap_remove(at), named: true }));
    }
    let on = hub.rounds.question_of(chat);
    let at = open.iter().position(|q| Some(&q.id) == on.as_ref()).or((open.len() == 1).then_some(0));
    match at {
        Some(at) => Ok(Some(Answering { question: open.swap_remove(at), named: false })),
        None if open.is_empty() => Ok(None),
        None => bail!("several requests are open: specify replyTo"),
    }
}

/// `text`, from the running turn of `chat`, answers `answering`: now when it names the question or nothing started for
/// it still runs, else as what it has to say so far.
pub(crate) fn answer(hub: &Hub, answering: &Answering, chat: &str, text: &str) -> Result<Value> {
    let Answering { question, named } = answering;
    let id = &question.id;
    let gone = || anyhow!("request {id} already ended");
    // Its turn has the reports it reads in hand.
    let turn = hub.store.open_round(&question.page)?.and_then(|round| round.side(&question.recipient).turn);
    let read = turn.map(|turn| turn.reports).unwrap_or_default();
    if !named && (left_for(hub, question, &read) || asked_on(&hub.store.open_questions()?, question)) {
        let held = hub.ceilings.answers_at(chat);
        let end = End::Answered { text: text.to_owned(), held, shown: false };
        let line = end.line(hub, question).ok_or_else(gone)?;
        let _pages = hub.rounds.locked();
        hub.change_rounds(|c| {
            let mut kept = c.question(id)?.filter(Question::waits).ok_or_else(gone)?;
            c.add(&Lane::main(&kept.page), line.0, c.max_turn(&kept.page)?, &line.1)?;
            kept.under_way.get_or_insert_default().say(text.to_owned(), Level::of(held));
            c.save(&kept)
        })?;
        return Ok(json!({
            "requestId": id, "status": question.status(),
            "note": "Said here. What you started for this request still runs, so it stays open: your answer goes out \
                     once that is back and your turn on it ends, or now when you name the request in replyTo.",
        }));
    }
    let answer =
        End::Answered { text: team::conclusion::outward(text), held: hub.ceilings.answers_at(chat), shown: false };
    ensure!(end(hub, id, &answer), gone());
    Ok(json!({"requestId": id, "status": team::RequestStatus::Completed, "note": "Delivered as your reply."}))
}

/// Whether something asked for `question` in turn is still open, or on its way back (`open`: every open question).
pub(super) fn asked_on(open: &[Question], question: &Question) -> bool {
    open.iter().any(|q| q.serves.as_deref() == Some(&question.id))
}

/// Whether work the user can see still stands between `question` and its answer: a task its recipient handed out for it
/// (or its report on the way, unless its turn has it in hand: `read`, by task), or a follow-up it set.
pub(super) fn left_for(hub: &Hub, question: &Question, read: &[String]) -> bool {
    work::works_for(&hub.store, &question.recipient, &question.id, read) || hub.routines.follow_up_for(&question.id)
}

/// The recipient's computer, or the session it went to, has the letter that carries question `id`; `away`: it waits
/// for a computer that isn't there now. Whether the question still waits.
pub(crate) fn took(hub: &Hub, id: &str, away: bool) -> bool {
    let taken = {
        let _pages = hub.rounds.locked();
        hub.change_rounds(|c| {
            let Some(mut question) = c.question(id)?.filter(Question::waits) else { return Ok(None) };
            question.begun = !away;
            if let Some(letter) = question.letter.as_mut().filter(|letter| letter.session.is_none()) {
                letter.away = away;
                // The call that asked says so.
                question.under_way = away.then(|| UnderWay { told: true, ..UnderWay::default() });
            }
            c.save(&question)?;
            Ok(Some(question))
        })
    };
    let question = taken.unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't note that a letter arrived");
        None
    });
    // The page it was asked from may have waited for it alone.
    if away && let Some(question) = &question {
        if let Some(from) = &question.from {
            settle::settle(hub, &from.page);
        }
        settle::settle(hub, &question.page);
    }
    question.is_some()
}

/// The thread that asked question `id` is about to have its answer, under its box's lock: its task doesn't wait for it
/// any more. Whether it did: it may have asked again since.
pub(crate) fn wait_over(hub: &Hub, id: &str) -> Result<bool> {
    hub.change_rounds(|c| {
        let Some(mut question) = c.question(id)?.filter(|q| q.waiter.is_some()) else { return Ok(false) };
        question.waiter = None;
        c.save(&question)?;
        Ok(true)
    })
}

/// What `thread`'s task waits for: how each thing it asked was asked, until its answer reaches it.
pub fn waited(hub: &Hub, thread: &str) -> Vec<Via> {
    let open = hub.store.open_questions().unwrap_or_else(|error| {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't read what a thread waits for");
        Vec::new()
    });
    open.into_iter().filter(|q| q.waiter.as_deref() == Some(thread)).map(|q| q.via).collect()
}

/// Whether `thread`'s task waits for the answer to something it asked.
pub fn waits(hub: &Hub, thread: &str) -> bool {
    !waited(hub, thread).is_empty()
}

/// `thread`'s task is over, so it waits for nothing: an answer to what it asked another reopens it as it comes; what it
/// asked its own bot goes unanswered. True when that was so. Called under the box's lock.
pub fn task_over(hub: &Hub, thread: &str) -> bool {
    let _pages = hub.rounds.locked();
    let over = hub.change_rounds(|c| {
        let mut unanswered = false;
        for mut question in c.open_questions()? {
            if question.waiter.as_deref() != Some(thread) {
                continue;
            }
            question.waiter = None;
            if question.via == Via::AskChat && question.waits() {
                finish(c, &mut question, &End::failed(Reason::Over, "Its task ended first."), None)?;
                question.heard = true;
                unanswered = true;
            }
            c.save(&question)?;
        }
        Ok(unanswered)
    });
    over.unwrap_or_else(|error| {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't end what a thread waited for");
        false
    })
}

/// What others asked `thread` up to `until` (ms) and it hasn't answered: its task is over. Its own bot's questions about
/// finished work stand, whatever becomes of a later task.
pub fn asked_of(hub: &Hub, thread: &str, until: i64) -> Vec<Question> {
    let open = hub.store.open_questions().unwrap_or_else(|error| {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't read what a thread was asked");
        Vec::new()
    });
    let asked = |q: &Question| q.waits() && q.recipient == thread && q.via != Via::Finished && q.asked_at <= until;
    open.into_iter().filter(asked).collect()
}

/// `id`, a page, a bot or a thread, is about to be deleted: what waits there, or for it, ends.
pub fn gone(hub: &Hub, id: &str) {
    if conversation::get(&hub.store, id).is_some() {
        return settle::stop(hub, id);
    }
    let open = hub.store.open_questions().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read what a deleted bot was asked");
        Vec::new()
    });
    for question in open.into_iter().filter(|q| q.waits() && q.recipient == id) {
        end(hub, &question.id, &End::cut(&question, Reason::Stopped));
    }
}

/// Something started for question `id` is over with no turn to tell of it: with nothing else left for the question, it
/// ends with what that came to, at its level (`outcome`: work that was stopped, or whose report went home), or, where
/// there is nothing of it to tell, with what its recipient said last.
pub fn work_over(hub: &Hub, id: &str, outcome: Option<(&std::result::Result<String, String>, Access)>) {
    if hub.routines.stopping() {
        return;
    }
    let Ok(open) = hub.store.open_questions() else { return };
    let Some(question) = open.iter().find(|q| q.id == id && q.waits()) else { return };
    // A turn of its recipient's, or something asked for it, ends it.
    if left_for(hub, question, &[]) || asked_on(&open, question) || hub.rounds.locked().live(&open, question) {
        return;
    }
    let how = outcome.map_or_else(|| End::said_last(question), |(outcome, held)| End::of_work(outcome, held));
    end(hub, id, &how);
}

/// Who `side` of `page` is, as whoever reads there names them: a thread by its task.
pub(super) fn named(hub: &Hub, page: &BotConfig, side: &str) -> String {
    let peer = page.conversation.as_ref().and_then(|c| c.peer.as_ref()).filter(|peer| peer.id == side);
    if let Some(peer) = peer {
        return peer.name.clone();
    }
    let row = hub.store.bot(side).ok().flatten();
    row.map_or_else(|| hub.bot_name(side), |row| work::side_name(&hub.store, &row.config))
}
