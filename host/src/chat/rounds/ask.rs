//! Asking somebody on a page, and what becomes of it. A question waits until its recipient answers, passes or can't
//! ([`End`]), however many turns, further questions or tasks that takes, and whoever asked hears it once
//! ([`tell`]): a side's fork where they asked, once nothing else it asked for the same thing is still to come, or, for
//! what a home (a bot's chat, or a thread) asked itself, its fork on the question's page; somebody outside, as it ends. An
//! answer goes into a home as it came only where it has no fork to read it ([`to_home`]).

use super::{Coming, Due, Pages, go, opened_by, settle, wake};
use crate::access::stricter;
use crate::analytics::{self, Event};
use crate::chat::files::SharedFile;
use crate::chat::group::{across, chats};
use crate::chat::team::conversation::{self, Side};
use crate::chat::team::{self, BotReply};
use crate::chat::work::{self, names};
use crate::hub::Hub;
use crate::store::rounds::records::of_round;
use crate::store::rounds::{
    self, Back, Cause, Change, ForHome, Lead, Letter, Levels, Place, Question, Reason, Round, State, UnderWay, Via,
};
use crate::store::{BotConfig, EntryKind, Lane, now_ms};
use anyhow::{Result, anyhow, bail, ensure};
use codync_network::Access;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Something to ask on a page.
#[derive(Clone)]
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
    /// The thread that asks, as its message names it, where that isn't its author.
    pub signed: Option<names::Signed>,
    /// The page it is asked from, whose fork there reads the answer; none: the asker's home, or somebody outside.
    pub place: Option<&'a str>,
    /// The question the turn that asks is answering.
    pub serves: Option<String>,
    pub hops: u8,
    /// What its words carry, by whose they are, which holds the round it joins unless that is the one it is asked in.
    /// Asked from no page, all of it counts as whoever asks'.
    pub levels: Levels,
    /// The thread whose task waits for the answer.
    pub waiter: Option<String>,
    /// The recipient isn't one of this computer's bots or threads: a letter carries it.
    pub letter: Option<Letter>,
    /// How many of the asker's bot may wait to start, where the user set a limit.
    pub cap: Option<usize>,
}

/// The questions that are open, or none where they can't be read.
pub(crate) fn open_questions(hub: &Hub) -> Vec<Question> {
    hub.store.open_questions().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the open questions");
        Vec::new()
    })
}

/// What `author` says on a page: `text`, at the level it came at, which holds whoever reads it there later.
fn message(hub: &Hub, author: &str, text: &str, level: Access) -> Value {
    let mut data = json!({"text": text, "final": true, "author": author});
    if level.is_ceiling() {
        work::level::stamp(&mut data, level);
    }
    names::sign(hub, author, &mut data);
    data
}

/// Asks `ask` on its page ([`ask_each`]).
pub fn ask(hub: &Hub, ask: &Ask<'_>) -> Result<Question> {
    ask_each(hub, std::slice::from_ref(ask))?.pop().ok_or_else(|| anyhow!("nothing was asked"))
}

/// One message that asks each of `asks`, whose page, words and asker are the same, in the round that is open there or a
/// new one: that message, the round's capsule in each side's chat or thread, and each recipient's turn, unless a letter
/// carries it. Several answer at the same time.
pub fn ask_each(hub: &Hub, asks: &[Ask<'_>]) -> Result<Vec<Question>> {
    let ask = asks.first().ok_or_else(|| anyhow!("nobody to ask"))?;
    let capsules = conversation::placed(hub, asks);
    let led = if ask.place == Some(ask.page) { hub.rounds.depth(ask.page, ask.from.id()) } else { 0 };
    let depth = led + 1;
    super::limits::deep(hub, ask.page, depth)?;
    let mut pages = hub.rounds.locked();
    let carries = match ask.place {
        Some(_) => ask.levels.clone(),
        None => Levels::from(&rounds::place(None, &ask.back, ask.from.id()), ask.levels.strictest()),
    };
    // Said in the round that is open on its own page, it is held there by what that round has, and by the rules, which
    // are read each turn: it brings what is neither.
    let joins = if ask.place == Some(ask.page) { hub.store.open_round(ask.page)? } else { None };
    let (asked, brings) = if let Some(round) = &joins {
        let brings = carries.besides(ask.page);
        (Heard::in_round(hub, round, ask.from.id()).levels().with(&brings), brings)
    } else {
        (carries.clone(), carries)
    };
    let mut data = message(hub, ask.from.id(), ask.text, asked.strictest());
    if let Some(thread) = &ask.signed {
        data[names::FROM] = serde_json::to_value(thread)?;
    }
    from_chat(&mut data, hub, ask.page, ask.place, ask.signed.is_some());
    // The id of a letter from another computer is that computer's choice.
    for ask in asks {
        ensure!(hub.store.question(ask.id)?.is_none(), "that request was already taken");
    }
    let open = hub.store.open_questions()?;
    if let (Some(cap), Some(bot)) = (ask.cap, ask.back.bot())
        && waiting_of(&open, bot) + asks.len() > cap
    {
        return Err(team::Full(cap).into());
    }
    let (questions, round) = hub.change_rounds(|c| {
        let (round, opened) = c.join(ask.page, ask.from.id(), &brings)?;
        let entry = c.add(&Lane::main(ask.page), EntryKind::Agent, c.max_turn(ask.page)? + 1, &data)?;
        let record = of_round(ask.page, round.n);
        for capsule in &capsules {
            let turn = c.max_turn(&capsule.home)? + i64::from(capsule.opens_turn);
            c.capsule(&capsule.home, &record, ask.page, turn, &capsule.to)?;
        }
        let from = match ask.place {
            Some(page) if page == ask.page => Some(round.clone()),
            Some(page) => c.open_round(page)?,
            None => None,
        };
        let owed = |from: &Round| ask.back.home().filter(|home| from.side(home).owes_answer(from.n)).map(str::to_owned);
        let asks_on = from.as_ref().filter(|_| ask.serves.is_none()).and_then(owed);
        let from = from.map(|from| Place { page: from.page, round: from.n });
        let questions = asks.iter().map(|ask| Question {
            id: ask.id.to_owned(),
            page: ask.page.to_owned(),
            round: round.n,
            entry: entry.clone(),
            asker: ask.from.id().to_owned(),
            from: from.clone(),
            for_home: if asks_on.is_some() { ForHome::AskedOn } else { ForHome::No },
            recipient: ask.to.id().to_owned(),
            name: ask.name.to_owned(),
            state: State::Waiting,
            reason: None,
            detail: None,
            serves: ask.serves.clone(),
            via: ask.via,
            lead: ask.lead.clone(),
            back: ask.back.clone(),
            asked: asked.clone(),
            hops: ask.hops,
            depth,
            waiter: ask.waiter.clone(),
            begun: false,
            // A session reads its mail by itself, and the call that asked says so.
            under_way: ask
                .letter
                .as_ref()
                .and_then(|l| l.session.as_ref())
                .map(|_| UnderWay { told: true, ..UnderWay::default() }),
            answer: None,
            held: Levels::default(),
            heard: false,
            letter: ask.letter.clone(),
            asked_at: now_ms(),
            ended_at: None,
        });
        let questions: Vec<Question> = questions.collect();
        for question in &questions {
            c.save(question)?;
            if let (Some(side), Some(from)) = (&asks_on, &question.from) {
                c.side(&from.page, from.round, side, |_, state| state.asks_on(from.round, &question.id))?;
            }
            if let (Some(home), Some(from)) = (ask.back.home().filter(|_| ask.serves.is_none()), &question.from) {
                let looks = c.round(&from.page, from.round)?.is_some_and(|round| !round.side(home).watches.is_empty());
                if looks {
                    c.side(&from.page, from.round, home, |_, state| state.looks_ask(&question.id))?;
                }
            }
        }
        Ok((questions, opened.then_some(round)))
    })?;
    let here: Vec<&Question> = questions.iter().filter(|question| question.letter.is_none()).collect();
    if !here.is_empty() {
        for question in &here {
            pages.page(ask.page).add(Due::asked(question, here.len() > 1));
        }
        go(hub, &mut pages, ask.page);
    }
    drop(pages);
    if let Some(round) = round {
        opened_by(hub, &round, Cause::Question.word());
    }
    Ok(questions)
}

/// Notes in `data`, a message of a member's on `page`, a group's, that it wrote it in its own chat: not in its turn there,
/// and not in a thread, which is named beside it (`signed`).
fn from_chat(data: &mut Value, hub: &Hub, page: &str, place: Option<&str>, signed: bool) {
    let in_group = || conversation::get(&hub.store, page).is_some_and(|page| conversation::is_group(&page));
    if place != Some(page) && !signed && in_group() {
        data["fromChat"] = true.into();
    }
}

/// Words a bot puts on a page, which ask nobody.
pub struct Post<'a> {
    pub page: &'a str,
    pub from: &'a str,
    pub text: &'a str,
    pub signed: Option<&'a names::Signed>,
    /// The home they come from. None: it is on another computer.
    pub home: Option<&'a BotConfig>,
    pub levels: &'a Levels,
    /// What tells them from the same words sent again, where another computer sent them.
    pub nonce: Option<&'a str>,
    /// The files that come with them, one spoken (`voice`).
    pub files: &'a [SharedFile],
    pub voice: bool,
}

/// Puts `post` on its page, in the round that is open there or one of its own, which is over at once: everybody there
/// reads it with their next turn.
pub fn post(hub: &Hub, post: &Post<'_>) -> Result<()> {
    let mut data = message(hub, post.from, post.text, post.levels.strictest());
    if let Some(thread) = post.signed {
        data[names::FROM] = serde_json::to_value(thread)?;
    }
    from_chat(&mut data, hub, post.page, None, post.signed.is_some());
    if let Some(nonce) = post.nonce {
        data["clientNonce"] = nonce.into();
    }
    if !post.files.is_empty() {
        data["files"] = json!(post.files);
    }
    if post.voice {
        data["voiceNote"] = true.into();
    }
    let page = conversation::get(&hub.store, post.page).ok_or_else(|| anyhow!("that conversation is gone"))?;
    let home = post.home.map(|home| (home, conversation::capsule(hub, &page, home)));
    let opened = {
        let _pages = hub.rounds.locked();
        hub.change_rounds(|c| {
            let (round, opened) = c.join(post.page, post.from, post.levels)?;
            c.add(&Lane::main(post.page), EntryKind::Agent, c.max_turn(post.page)? + 1, &data)?;
            if let Some((home, to)) = &home {
                let turn = c.max_turn(&home.id)?;
                c.capsule(&home.id, &of_round(post.page, round.n), post.page, turn, to)?;
            }
            Ok(opened.then_some(round))
        })?
    };
    if let Some(round) = opened {
        opened_by(hub, &round, "post");
        settle::settle(hub, post.page);
    }
    Ok(())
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

/// What a side of a page may repeat in whatever it says there now.
pub struct Heard {
    /// What was said in its round.
    said: Levels,
    /// The level the page's threads act at, whose words are never freer.
    acts_as: Access,
}

impl Heard {
    /// By `side` of `page`, in the round its running turn is in, also once a Stop closed that and another one is open, or
    /// in the newest while it has none. What can't be read holds as Ask.
    pub fn on(hub: &Hub, page: &str, side: &str) -> Self {
        let of = hub.rounds.locked().round_of(page, side);
        let round = of.map_or_else(|| hub.store.newest_round(page), |n| hub.store.round(page, n));
        let said = round.map(|round| round.map(|round| round.levels).unwrap_or_default());
        let said = said.unwrap_or_else(|error| {
            tracing::warn!(page, error = format!("{error:#}"), "couldn't read what a round is held to");
            Levels::of_others(Access::Ask)
        });
        Self { said, acts_as: Self::acts_as(hub, page, side) }
    }

    /// By `side` in `round` of its page.
    fn in_round(hub: &Hub, round: &Round, side: &str) -> Self {
        Self { said: round.levels.clone(), acts_as: Self::acts_as(hub, &round.page, side) }
    }

    fn acts_as(hub: &Hub, page: &str, side: &str) -> Access {
        let talk = conversation::get(&hub.store, page);
        talk.map_or(Access::Ask, |talk| conversation::threads_act_as(hub, &talk, side))
    }

    /// The level of all of it.
    pub fn level(&self) -> Access {
        stricter(self.said.strictest(), self.acts_as)
    }

    /// All of it, by whose words it is.
    fn levels(self) -> Levels {
        self.said.with(&Levels::of_others(self.acts_as))
    }

    /// What others than whoever asked `question` had said: its answer carries that beside its own words'.
    pub fn besides(&self, question: &Question) -> Levels {
        self.said.besides(&question.place()).with(&Levels::of_others(self.acts_as))
    }
}

/// What `reply` to `question` holds the round on `page` by that reads it. One read where it was given brings nothing
/// that isn't there.
pub(super) fn brings(question: &Question, reply: &BotReply, page: &str) -> Levels {
    if question.page == page { Levels::default() } else { reply.levels().clone() }
}

/// How a question ends.
#[derive(Clone, Debug)]
pub enum End {
    /// `shown`: its page says the words already. `held`: what holds them beside the question's own words
    /// ([`Question::held`]).
    Answered { text: String, held: Levels, shown: bool },
    /// Its recipient had nothing to add.
    Passed,
    /// `held`: what holds the words others said on the way, which `why` may repeat.
    Failed { why: String, reason: Reason, held: Levels },
}

impl End {
    /// For `why`, which repeats nothing others said.
    pub fn failed(reason: Reason, why: impl std::fmt::Display) -> Self {
        Self::Failed { why: why.to_string(), reason, held: Levels::default() }
    }

    /// Its recipient, or work handed out for it, didn't finish, for `why`, which may repeat what `held` holds.
    pub(super) fn unfinished(why: &str, held: Levels) -> Self {
        Self::Failed { why: team::no_reply::did_not_finish(why).to_string(), reason: Reason::Error, held }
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
        let last = question.under_way.as_ref().and_then(|u| Some((u.said.clone()?, u.held.clone())));
        last.map_or(Self::Passed, |(text, held)| Self::Answered { text, held, shown: true })
    }

    /// What work handed out for a question answers it with, no turn having said anything of it: its report's words, or
    /// why it didn't finish, held as `held` says.
    pub(super) fn of_work(outcome: &std::result::Result<String, String>, held: Levels) -> Self {
        match outcome {
            Ok(text) => Self::Answered { text: text.clone(), held, shown: false },
            Err(why) => Self::unfinished(why, held),
        }
    }

    /// What the page shows of it on `question`: the recipient's words, or why there are none.
    pub(super) fn line(&self, hub: &Hub, question: &Question) -> Option<(EntryKind, Value)> {
        match self {
            Self::Answered { text, held, shown: false } => {
                let level = stricter(question.asked.strictest(), held.strictest());
                Some((EntryKind::Agent, message(hub, &question.recipient, text, level)))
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
            question.answer = (!question.heard).then(|| codync_agent::acp::truncate(text, team::MAX_MESSAGE_BYTES));
            question.held = held.clone();
        }
        End::Passed => question.state = State::Passed,
        End::Failed { why, reason, held } => {
            question.state = State::Failed;
            question.reason = Some(*reason);
            question.detail = Some(why.clone());
            question.held = held.clone();
        }
    }
    if let Some((kind, data)) = line {
        c.add(&Lane::main(&question.page), *kind, c.max_turn(&question.page)?, data)?;
        says(c, question, &question.others())?;
    }
    c.save(question)
}

/// `question`'s page now has words on the way to its answer that others' hold as `held` says: so is the round they are in,
/// for whoever reads them there.
fn says(c: &mut Change<'_>, question: &Question, held: &Levels) -> Result<()> {
    if let Some(round) = c.newest_round(&question.page)? {
        c.hold(round, held)?;
    }
    Ok(())
}

/// Ends question `id` as `end` says, unless it ended already, and whoever asked hears so. Whether it ended here.
pub fn end(hub: &Hub, id: &str, end: &End) -> bool {
    end_after(hub, id, end, 0)
}

/// [`end`], with its chain at least `hops` handoffs long by now.
pub(crate) fn end_after(hub: &Hub, id: &str, end: &End, hops: u8) -> bool {
    let ended = {
        let _pages = hub.rounds.locked();
        close(hub, id, end, None, |question| question.hops = question.hops.max(hops))
    };
    ended_as(hub, ended)
}

/// What follows once [`close`] wrote that a question ended. Whether it did.
fn ended_as(hub: &Hub, ended: Option<Question>) -> bool {
    let Some(question) = ended else { return false };
    over(hub, &question);
    settle::settle(hub, &question.page);
    true
}

/// The letter that carries question `id` couldn't go, as the call that asked says: it ends, and nobody is told again.
pub(crate) fn refused(hub: &Hub, id: &str, why: &anyhow::Error) {
    end_heard(hub, id, &End::failed(Reason::Refused, format!("{why:#}")));
}

/// The thread that asked question `id` has its answer as new words for its work (`work::update`): it ends, and nobody is
/// told again.
pub(crate) fn answered_in_words(hub: &Hub, id: &str) {
    end_heard(hub, id, &End::Answered { text: String::new(), held: Levels::default(), shown: true });
}

/// Ends question `id` as `end` says, which whoever asked knows already.
fn end_heard(hub: &Hub, id: &str, end: &End) {
    let ended = {
        let _pages = hub.rounds.locked();
        close(hub, id, end, None, |question| (question.heard, question.waiter) = (true, None))
    };
    let Some(question) = ended else { return };
    count(hub, &question);
    steps_aside(hub, &question);
    settle::settle(hub, &question.page);
}

/// Writes that question `id` ended as `end` says, with `line` on its page, or else what `end` shows there by itself, and
/// what `also` changes of it, under the pages' lock. None when it ended already.
fn close(
    hub: &Hub,
    id: &str,
    end: &End,
    line: Option<(EntryKind, Value)>,
    also: impl FnOnce(&mut Question),
) -> Option<Question> {
    let question = match hub.store.question(id) {
        Ok(question) => question.filter(Question::waits)?,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read a question");
            return None;
        }
    };
    let line = line.or_else(|| end.line(hub, &question));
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
    ended(hub, question);
    tell(hub, question);
}

/// [`over`], as the user stopped `question`'s page: no turn starts there again to say so.
pub(super) fn stopped(hub: &Hub, question: &Question) {
    ended(hub, question);
    tell_of(hub, question, true);
}

fn ended(hub: &Hub, question: &Question) {
    if question.reason == Some(Reason::Stopped) {
        team::remote::stopped(hub, question);
    }
    count(hub, question);
}

/// `question_ended`: how, why, whether work was left behind it for a while, and whether it was [`of_ended_work`].
fn count(hub: &Hub, question: &Question) {
    let properties = json!({
        "state": question.state, "reason": question.reason, "underWay": question.under_way.is_some(),
        "endedThread": of_ended_work(hub, question),
    });
    analytics::capture(hub, Event::QuestionEnded, properties.as_object().cloned().unwrap_or_default());
}

/// Whether whoever has a thread work asked it `question`, and that work is over by now.
pub(super) fn of_ended_work(hub: &Hub, question: &Question) -> bool {
    question.via == Via::OwnThread
        && hub.store.bot(&question.recipient).ok().flatten().is_some_and(|row| !work::works_on(&hub.store, &row.config))
}

/// Nobody has a turn left to take for `question`, which still waits: for work, or an answer that waits for work. A fork
/// that asked it is told so once ([`tell`]).
fn left_to_wait(hub: &Hub, question: &Question) {
    if question.under_way.as_ref().is_some_and(|so_far| so_far.told) {
        steps_aside(hub, question);
    } else {
        tell(hub, question);
    }
}

/// `question` keeps nobody waiting any more, as whoever asked it knows: what waited for it alone goes on. The fork that
/// asked it reads what else came back, or what that fork was answering has nobody left at work on it either.
fn steps_aside(hub: &Hub, question: &Question) {
    if hub.routines.stopping() {
        return;
    }
    if let (Some(from), Some(home)) = (&question.from, question.back.home()) {
        let asked_for = question.serves.as_deref();
        let came = to_read(&hub.rounds.locked(), &open_questions(hub), home, &from.page, asked_for);
        // The round there is held already by what came back into it.
        let due = || Due::new(home, Cause::Answers, question.serves.clone());
        if !came.is_empty() && wake(hub, &from.page, &Levels::default(), due()) {
            return;
        }
    }
    if let Some(asked_for) = &question.serves {
        work_over(hub, asked_for, None);
    }
    if let Some(from) = &question.from {
        settle::settle(hub, &from.page);
    }
}

/// Whoever asked `question` hears how it ended, or, from a page, that only work is left to wait for. A host going down
/// tells nobody: the next one does ([`super::restore`]).
pub(in crate::chat) fn tell(hub: &Hub, question: &Question) {
    tell_of(hub, question, false);
}

/// [`tell`], `stopped` when the user just stopped its page.
fn tell_of(hub: &Hub, question: &Question, stopped: bool) {
    // The user stopped the talk it was asked in: the answer stays where it was given.
    if question.heard || hub.routines.stopping() {
        return;
    }
    match &question.back {
        Back::Home { home, .. } => to_home(hub, home, question, stopped),
        // Only a fork, which could end its own part meanwhile, is told that something is under way.
        _ if question.waits() => {}
        // Its computer asks for it, and may ask again: `team::remote::look` lets go of it.
        Back::Group { .. } => across::ended(hub, question, now_ms()),
        // Heard once its computer has the letter.
        Back::Computer { .. } => team::remote::answered(hub, question),
        Back::Mailbox { .. } => {
            team::assistant::question_answered(hub, question);
            heard(hub, &question.id);
        }
    }
}

/// `home`, a bot's chat or a thread, asked `question`, itself or in a fork of its: one of its forks reads how that ended,
/// and decides what its home hears of it. That is the one where it asked, else the one on the question's own page. The
/// home has the outcome as it came only where neither is there, or where the user just `stopped` the question's page.
fn to_home(hub: &Hub, home: &str, question: &Question, stopped: bool) {
    // A deleted one has nobody to hear it; the page shows it.
    if hub.store.bot(home).ok().flatten().is_none_or(|row| row.deleted) {
        return unheard(hub, &question.id);
    }
    if question.from.is_none() && question.waits() {
        return;
    }
    let pages = [question.from.as_ref().map(|from| from.page.clone()), (!stopped).then(|| question.page.clone())];
    let page = pages.into_iter().flatten().find(|page| chats::member_of(hub, page, home));
    match page {
        Some(page) => to_fork(hub, home, &page, question, &BotReply::of(hub, question, home)),
        None if question.waits() => {}
        None => team::conclusion::answer_home(hub, home, question),
    }
}

/// Question `id` ended with nobody left to hear it, nor to wait for it.
fn unheard(hub: &Hub, id: &str) {
    heard(hub, id);
    if let Err(error) = wait_over(hub, id) {
        tracing::warn!(error = format!("{error:#}"), "couldn't end what a thread that is gone waited for");
    }
}

/// What holds words that quote `question` and tell what came of it, `reply`: also where nothing did.
pub(in crate::chat) fn told_at(question: &Question, reply: &BotReply) -> Access {
    stricter(question.level(), reply.hold().access())
}

/// `home`'s fork on `page` gets a turn on what it asked there for the same thing as `question`, once none of that still
/// has somebody at work on it: `reply` came.
fn to_fork(hub: &Hub, home: &str, page: &str, question: &Question, reply: &BotReply) {
    let brings = brings(question, reply, page);
    let mut pages = hub.rounds.locked();
    let asked = hub.change_rounds(|c| {
        let (round, opened) = c.join(page, &question.recipient, &brings)?;
        let asked_in = question.asked_in(page).unwrap_or(round.n);
        let round = c.came_back(round, asked_in, &question.asked)?;
        // Given here, maybe in a round that is over.
        if question.page == page {
            says(c, question, &question.others())?;
        }
        // Asked by the chat or a thread, which don't read it: from here on it was asked here, for that home.
        if question.from.as_ref().is_none_or(|from| from.page != page)
            && let Some(mut kept) = c.question(&question.id)?
        {
            kept.from = Some(Place { page: page.to_owned(), round: round.n });
            kept.for_home = ForHome::Asked;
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
    // Those asked in the same message by a home, too: only what ended was put to its fork yet.
    let with_it = open.iter().filter(|q| q.entry == question.entry && q.back.home() == Some(home));
    let mut asked = asked_with(&open, home, page, question.serves.as_deref()).chain(with_it);
    if !asked.any(|q| pages.live(&open, q)) {
        pages.page(page).add(Due::new(home, Cause::Answers, question.serves.clone()));
        go(hub, &mut pages, page);
    }
    drop(pages);
    if let Some(round) = round {
        opened_by(hub, &round, Cause::Answers.word());
    }
}

/// What `home`'s fork on `page` asked from there for `question`, and hasn't heard the end of. What the home asked itself is
/// one of them once it ended ([`to_fork`]).
fn asked_with<'a>(
    open: &'a [Question],
    home: &'a str,
    page: &'a str,
    question: Option<&'a str>,
) -> impl Iterator<Item = &'a Question> {
    open.iter().filter(move |q| {
        q.back.home() == Some(home)
            && q.from.as_ref().is_some_and(|from| from.page == page)
            && q.serves.as_deref() == question
            && !q.heard
    })
}

/// What `home`'s fork on `page` asked for `question` that its next turn there reads: what ended, and what is under way
/// and it wasn't told of. None while somebody still has a turn to take for any of it.
pub(super) fn to_read(
    pages: &Pages,
    open: &[Question],
    home: &str,
    page: &str,
    question: Option<&str>,
) -> Vec<Question> {
    if asked_with(open, home, page, question).any(|q| pages.live(open, q)) {
        return Vec::new();
    }
    let news = |q: &&Question| !q.waits() || q.under_way.as_ref().is_some_and(|so_far| !so_far.told);
    asked_with(open, home, page, question).filter(news).cloned().collect()
}

/// What [`to_read`] says of `side`'s fork on `page`: only what ended.
pub(super) fn unread(hub: &Hub, page: &str, side: &str, question: Option<&str>) -> Vec<Question> {
    let open = open_questions(hub);
    let unread = to_read(&hub.rounds.locked(), &open, side, page, question);
    unread.into_iter().filter(|q| !q.waits()).collect()
}

/// Whoever asked question `id` has its answer.
pub fn heard(hub: &Hub, id: &str) {
    let saved = hub.change_rounds(|c| {
        if let Some(mut question) = c.question(id)?.filter(|q| !q.waits() && !q.heard) {
            hear(&mut question);
            c.save(&question)?;
        }
        Ok(())
    });
    if let Err(error) = saved {
        crate::analytics::errors::host_error!(hub, "couldn't note an answer was heard", error: &error);
    }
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
    /// The page has the words already: the same message asked others there.
    said: bool,
}

impl Answering {
    /// As a message answers it that its page has already.
    pub fn said(self) -> Self {
        Self { said: true, ..self }
    }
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
        // Its thread asks in an app's name.
        (_, Some(peer)) if q.asker == peer.id => [to, named.as_str()].iter().any(|n| *n == peer.id || *n == peer.name),
        // A thread asks another bot under its own bot's address.
        (Back::Home { bot, .. }, _) if q.via == Via::ToBot && *bot != q.recipient => named == *bot || named == q.asker,
        _ => named == q.asker,
    };
    let mut open: Vec<Question> = hub
        .store
        .open_questions()?
        .into_iter()
        .filter(|q| q.waits() && q.page == page.id && q.recipient == side && asked_by(q))
        .collect();
    if let Some(id) = reply_to {
        let at = open.iter().position(|q| q.id == id);
        let at = at.ok_or_else(|| anyhow!("no open request {id} from that recipient in this conversation"))?;
        return Ok(Some(Answering { question: open.swap_remove(at), named: true, said: false }));
    }
    let on = hub.rounds.question_of(chat);
    let at = open.iter().position(|q| Some(&q.id) == on.as_ref()).or((open.len() == 1).then_some(0));
    match at {
        Some(at) => Ok(Some(Answering { question: open.swap_remove(at), named: false, said: false })),
        None if open.is_empty() => Ok(None),
        None => bail!("several requests are open: specify replyTo"),
    }
}

/// `text`, from the running turn that has `answering`, answers it: now when it names the question or nothing started for
/// it still runs, else as what it has to say so far.
pub(crate) fn answer(hub: &Hub, answering: &Answering, text: &str) -> Result<Value> {
    let Answering { question, named, said } = answering;
    let id = &question.id;
    let gone = || anyhow!("request {id} already ended");
    // Its turn has the reports it reads in hand.
    let turn = hub.store.open_round(&question.page)?.and_then(|round| round.side(&question.recipient).turn);
    let read = turn.as_ref().map(|turn| turn.why.reports()).unwrap_or_default();
    let heard = Heard::on(hub, &question.page, &question.recipient);
    let held = heard.besides(question);
    // A later round reads it on the page, whoever asks there then: it is held by all its turn had read, as anything else
    // that turn says is.
    let line = |text: &str| {
        let level = stricter(question.asked.strictest(), heard.level());
        (EntryKind::Agent, message(hub, &question.recipient, text, level))
    };
    if !named && left_for(hub, &hub.store.open_questions()?, question, read) {
        let line = line(text);
        let _pages = hub.rounds.locked();
        hub.change_rounds(|c| {
            let mut kept = c.question(id)?.filter(Question::waits).ok_or_else(gone)?;
            if !said {
                c.add(&Lane::main(&kept.page), line.0, c.max_turn(&kept.page)?, &line.1)?;
            }
            says(c, &kept, &held)?;
            kept.under_way.get_or_insert_default().say(text.to_owned(), held);
            c.save(&kept)
        })?;
        return Ok(json!({
            "requestId": id, "state": question.state,
            // interface-text-ok: the bot that answered reads it
            "note": "Said here. What you started for this request still runs, so it stays open: your answer goes out \
                     once that is back and your turn on it ends, or now when you name the request in replyTo.",
        }));
    }
    let text = team::conclusion::outward(text);
    let line = line(&text);
    let answer = End::Answered { text, held, shown: true };
    let ended = {
        let _pages = hub.rounds.locked();
        close(hub, id, &answer, (!said).then_some(line), |_| {})
    };
    ensure!(ended_as(hub, ended), gone());
    // interface-text-ok: the bot that answered reads it
    Ok(json!({"requestId": id, "state": State::Answered, "note": "Delivered as your reply."}))
}

/// How far a question got, for a computer that asks ([`Back::Group`]).
pub enum Progress {
    /// Somebody still has a turn to take for it.
    Turn,
    /// Only work is left.
    UnderWay,
    Over,
}

/// How far `question` got. One that waits for work alone counts as told from now on.
pub fn progress(hub: &Hub, question: &Question) -> Result<Progress> {
    if !question.waits() {
        return Ok(Progress::Over);
    }
    let open = hub.store.open_questions()?;
    let pages = hub.rounds.locked();
    if pages.coming(hub, &open, question, &[]) != Coming::Work {
        return Ok(Progress::Turn);
    }
    // Whoever asks looks again and again: only the first time has anything to save.
    if question.under_way.as_ref().is_some_and(|so_far| so_far.told) {
        return Ok(Progress::UnderWay);
    }
    hub.change_rounds(|c| {
        // It may have ended just now, which the next look finds.
        let Some(mut question) = c.question(&question.id)?.filter(Question::waits) else { return Ok(Progress::Turn) };
        hear(&mut question);
        c.save(&question)?;
        Ok(Progress::UnderWay)
    })
}

/// Whether something started for `question` still stands between it and its answer: something asked for it in turn that
/// is open or on its way back (`open`: every open question), a task its recipient handed out for it (or its report on
/// the way, unless its turn has it in hand: `read`), a follow-up it set, or a card it put up.
pub(super) fn left_for(hub: &Hub, open: &[Question], question: &Question, read: &[work::Report]) -> bool {
    open.iter().any(|q| q.serves.as_deref() == Some(&question.id))
        || work::works_for(&hub.store, &question.recipient, &question.id, read)
        || hub.routines.follow_up_for(&question.id)
        || super::cards::waits_for(hub, question)
}

/// The recipient's computer, or the session it went to, has the letter that carries question `id`; `away`: it waits
/// for a computer that isn't there now. Whether the question still waits.
pub(crate) fn took(hub: &Hub, id: &str, away: bool) -> bool {
    let taken = {
        let _pages = hub.rounds.locked();
        hub.change_rounds(|c| {
            let Some(mut question) = c.question(id)?.filter(Question::waits) else { return Ok(None) };
            question.begun = !away;
            // A session reads it by itself, there or not.
            if question.letter.as_ref().is_some_and(|letter| letter.session.is_none()) {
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
    if away && let Some(question) = &question {
        steps_aside(hub, question);
        settle::settle(hub, &question.page);
    }
    question.is_some()
}

/// The computer that has `question` took so long over it that only work can be left there: nobody waits on a turn for it
/// any more. Its answer opens a round, as work's does.
pub(crate) fn takes_long(hub: &Hub, question: &Question) {
    let marked = {
        let _pages = hub.rounds.locked();
        hub.change_rounds(|c| {
            let waits = |q: &Question| q.waits() && q.under_way.is_none();
            let Some(mut question) = c.question(&question.id)?.filter(waits) else { return Ok(None) };
            question.under_way = Some(UnderWay::default());
            c.save(&question)?;
            Ok(Some(question))
        })
    };
    match marked {
        Ok(Some(question)) => {
            left_to_wait(hub, &question);
            settle::settle(hub, &question.page);
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't note that an answer takes long"),
    }
}

/// The thread that asked question `id` waits for its answer no more.
fn wait_over(hub: &Hub, id: &str) -> Result<()> {
    hub.change_rounds(|c| {
        let Some(mut question) = c.question(id)?.filter(|q| q.waiter.is_some()) else { return Ok(()) };
        question.waiter = None;
        c.save(&question)
    })
}

/// Whom a thread's task waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitsFor {
    ItsBot,
    Another,
}

/// What each thread's task waits for: whose answer to something it asked, until that is on its way to it.
pub fn waiting(hub: &Hub) -> HashMap<String, Vec<WaitsFor>> {
    let mut all: HashMap<String, Vec<WaitsFor>> = HashMap::new();
    for question in open_questions(hub) {
        let own = question.back.bot() == Some(&question.recipient);
        if let Some(thread) = question.waiter {
            all.entry(thread).or_default().push(if own { WaitsFor::ItsBot } else { WaitsFor::Another });
        }
    }
    match hub.store.workflow_waiters() {
        Ok(homes) => {
            for home in homes {
                all.entry(home).or_default().push(WaitsFor::Another);
            }
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't list workflow waiters"),
    }
    all
}

/// Whether `thread`'s task waits for the answer to something it asked, or has it coming: one that is on its way to the
/// thread, which it reads as its next message, isn't there yet.
pub fn waits(hub: &Hub, thread: &str) -> bool {
    let waits = hub.store.has_waiter(thread).unwrap_or_else(|error| {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't look at what a thread waits for");
        false
    });
    waits || team::conclusion::brings(hub, thread)
}

/// `thread`'s task is over, so it waits for nothing: an answer still to come stays in its records. Called under the box's
/// lock; [`asked_for_nothing`] has the rest.
pub fn task_over(hub: &Hub, thread: &str) {
    let _pages = hub.rounds.locked();
    let over = hub.change_rounds(|c| {
        c.detach_workflows(thread)?;
        for mut question in c.open_questions()? {
            if question.waiter.as_deref() == Some(thread) {
                question.waiter = None;
                c.save(&question)?;
            }
        }
        Ok(())
    });
    if let Err(error) = over {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't end what a thread waited for");
    }
}

/// What `thread` itself asked up to `until` (ms) and nobody took up goes unanswered: its task is over.
pub fn asked_for_nothing(hub: &Hub, thread: &str, until: i64) {
    let its_own = |q: &Question| q.from.is_none() && q.back.home() == Some(thread) && q.asked_at <= until;
    for question in open_questions(hub).iter().filter(|q| q.waits() && !q.begun && its_own(q)) {
        let end = End::cut(question, Reason::Over);
        let ended = {
            let _pages = hub.rounds.locked();
            close(hub, &question.id, &end, None, |question| question.heard = true)
        };
        if let Some(question) = ended {
            self::ended(hub, &question);
            settle::settle(hub, &question.page);
        }
    }
}

/// What `id`, a bot or a thread, was asked and hasn't answered.
pub fn unanswered(hub: &Hub, id: &str) -> Vec<Question> {
    open_questions(hub).into_iter().filter(|q| q.waits() && q.recipient == id).collect()
}

/// What others asked `thread` up to `until` (ms) and it hasn't answered: its task is over. The questions of whoever has
/// it work stand, its bot's or the outside party's that started it: its fork answers those after the work ended too.
pub fn asked_of(hub: &Hub, thread: &str, until: i64) -> Vec<Question> {
    let mut asked = unanswered(hub, thread);
    asked.retain(|q| q.via != Via::OwnThread && q.asked_at <= until);
    asked
}

/// `id`, a page, a bot or a thread, is about to be deleted: what waits there, or for it, ends.
pub fn gone(hub: &Hub, id: &str) {
    if conversation::get(&hub.store, id).is_some() {
        return settle::stop(hub, id);
    }
    for question in unanswered(hub, id) {
        end(hub, &question.id, &End::cut(&question, Reason::Stopped));
    }
}

/// Something started for question `id` is over with no turn to tell of it. With only work left, whoever asked waits for
/// that alone ([`left_to_wait`]). With nothing else left, the question ends: with why its work was `stopped`, or, where
/// there is nothing of it to tell, with what its recipient said last.
pub fn work_over(hub: &Hub, id: &str, stopped: Option<&str>) {
    if hub.routines.stopping() {
        return;
    }
    let open = open_questions(hub);
    let Some(question) = open.iter().find(|q| q.id == id && q.waits()) else { return };
    let coming = hub.rounds.locked().coming(hub, &open, question, &[]);
    match coming {
        Coming::Turn => {}
        Coming::Work => left_to_wait(hub, question),
        Coming::Nothing => {
            let stopped = stopped.map(|why| End::unfinished(why, Levels::default()));
            end(hub, id, &stopped.unwrap_or_else(|| End::said_last(question)));
        }
    }
}

/// `reports` on work for question `id`, which no turn of its recipient's tells of, end it as `end` says when nothing
/// else is left for it. Whether they did.
pub(super) fn ends_with(hub: &Hub, id: &str, reports: &[work::Report], end: &End) -> bool {
    let open = open_questions(hub);
    let Some(question) = open.iter().find(|q| q.id == id && q.waits()) else { return false };
    let coming = hub.rounds.locked().coming(hub, &open, question, reports);
    coming == Coming::Nothing && self::end(hub, id, end)
}
