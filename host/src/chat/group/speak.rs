//! A member speaks up in a group by itself: the report of a task it started there (`chat::work::deliver`), or a
//! follow-up it set there (`routines::follow_up`), comes back to its chat there, as both come back to its own chat when
//! they started in that one.
//!
//! It is a room turn of its own ([`Rooms::speak`](super::Rooms)): right away when none runs, else once the running one
//! ends; reports that wait for the same member join one turn. The user's next message or Stop drops one that hasn't
//! started: a report then goes to the member's own chat, so what its thread found is never lost, and a follow-up is
//! cancelled. The member speaks first; who its words @-mention answer once, each, and what they say pulls nobody else
//! in. When the member passes on a report, or the report went elsewhere, the group gets the host's line with how the
//! task ended (`chat::group::work::ended`), so the room still sees it end; a report whose turn failed or never ran goes
//! to the member's own chat too. A follow-up whose member left the group runs in its own chat.
//!
//! Two bots' conversation uses the same turns for what wakes one of them there: a request the other side sent, the
//! reply to one it sent from there, and a thread's question. Nobody else is pulled in after them.

use super::{Answer, Asked, Reply, TurnKind, ask_member, members};
use crate::agent::shim;
use crate::analytics::{self, Event};
use crate::chat::team::{self, BotReply};
use crate::chat::work::{self, FromGroup, Report};
use crate::hub::Hub;
use crate::remote::push::AlertSource;
use crate::store::{BotConfig, EntryKind, Lane, LimitKey};
use anyhow::Result;
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// Why a member speaks up.
pub enum Why {
    /// Reports of tasks it started in the group.
    Reports(Vec<Report>),
    /// A follow-up it set in the group came due: its id.
    FollowUp(String),
    /// A request to it in a conversation: its id.
    Request(String),
    /// The reply to a request it sent from a conversation.
    Reply(Box<BotReply>),
    /// A thread it started in a conversation asks it something.
    Question { prompt: String, hops: u8, hold: team::Hold, asked: work::ask_chat::Question },
}

impl Why {
    const REPORT: &str = "report";
}

/// A member waiting to speak up in a group.
pub struct Speak {
    pub member: String,
    pub why: Why,
}

impl Speak {
    /// `other` joins this one when both are reports of the same member's at the same level: `None`, else `other` back.
    pub(super) fn join(&mut self, other: Self) -> Option<Self> {
        let same_level = |a: &[Report], b: &[Report]| a.first().map(Report::access) == b.first().map(Report::access);
        match (&mut self.why, other) {
            (Why::Reports(reports), Self { member, why: Why::Reports(more) })
                if member == self.member && same_level(reports, &more) =>
            {
                reports.extend(more);
                None
            }
            (_, other) => Some(other),
        }
    }

    /// `group_spoke`'s `why`.
    const fn kind(&self) -> &'static str {
        match self.why {
            Why::Reports(_) => Why::REPORT,
            Why::FollowUp(_) => "followUp",
            Why::Request(_) => "request",
            Why::Reply(_) => "reply",
            Why::Question { .. } => "question",
        }
    }
}

/// How a member's speaking up went (`group_spoke`'s `outcome`).
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Outcome {
    /// It said something to the room.
    Spoke,
    /// It passed, or ran past the room's wait.
    Silent,
    /// Its turn failed or never ran, or a follow-up's couldn't begin.
    Failed,
    /// The user's message or Stop dropped it before it began.
    Dropped,
    /// It left the group, or the group was deleted, before it began.
    Left,
}

/// `bot`'s task started in `group` ended with `report`: the bot tells the room ([`run`]), or, when it is no longer
/// there, its own chat.
pub fn report(hub: &Hub, bot: &str, group: &FromGroup, report: Report) {
    let speak = Speak { member: bot.to_owned(), why: Why::Reports(vec![report]) };
    if super::chats::member_of(hub, &group.id, bot) {
        place(hub, &group.id, speak);
    } else {
        fall_back(hub, &group.id, speak, Outcome::Left);
    }
}

/// `bot`'s follow-up `id`, set in `group`, is due: the bot's turn there. False when it left the group: its own chat
/// takes the follow-up.
pub fn follow_up(hub: &Hub, bot: &str, group: &str, id: String) -> bool {
    if !super::chats::member_of(hub, group, bot) {
        return false;
    }
    place(hub, group, Speak { member: bot.to_owned(), why: Why::FollowUp(id) });
    true
}

/// Wakes `bot` in conversation `group` for the request `id`.
pub fn request(hub: &Hub, group: &str, bot: &str, id: String) {
    place(hub, group, Speak { member: bot.to_owned(), why: Why::Request(id) });
}

/// `reply`, to a request `bot` sent from conversation `group`, reaches it there.
pub fn reply(hub: &Hub, group: &str, bot: &str, reply: BotReply) {
    place(hub, group, Speak { member: bot.to_owned(), why: Why::Reply(Box::new(reply)) });
}

/// A thread `bot` started in conversation `group` asks it `prompt`.
pub fn question(
    hub: &Hub,
    group: &str,
    bot: &str,
    prompt: String,
    hops: u8,
    hold: team::Hold,
    asked: work::ask_chat::Question,
) {
    place(hub, group, Speak { member: bot.to_owned(), why: Why::Question { prompt, hops, hold, asked } });
}

/// Queues `speak` in `group`'s room, starting its turn when none runs.
fn place(hub: &Hub, group: &str, speak: Speak) {
    let lane = Lane::main(group);
    let Some(turn) = hub.groups.speak(&lane, speak) else { return };
    if let Some(hub) = hub.me() {
        super::spawn(&hub, group.to_owned(), lane, turn);
    } else {
        // The host is going away: a report is redelivered at its next start.
        tracing::warn!(group, "a member's words in a group found no host to run them");
    }
}

/// What the user's message or Stop in `group` dropped before it began.
pub(super) fn dropped(hub: &Hub, group: &str, speaks: Vec<Speak>) {
    for speak in speaks {
        fall_back(hub, group, speak, Outcome::Dropped);
    }
}

/// `speak` won't be heard in `group` (`outcome`): its reports go to the member's own chat, and the group gets each
/// task's line; its follow-up runs in the member's own chat when it left the group, else it is cancelled. A request
/// is cancelled; a reply goes to the member's own chat (`team::reply_home`); a question closes unanswered, and its
/// thread hears so.
fn fall_back(hub: &Hub, group: &str, speak: Speak, outcome: Outcome) {
    let home = outcome == Outcome::Left || matches!(speak.why, Why::Reports(_) | Why::Reply(_));
    captured(hub, speak.kind(), outcome, home, 0);
    match speak.why {
        Why::Reports(reports) => hand_home(hub, &speak.member, group, reports),
        Why::FollowUp(id) if outcome == Outcome::Left => hub.routines.hand_follow_up(hub, &speak.member, &id),
        Why::FollowUp(id) => hub.routines.drop_group_follow_up(hub, &id),
        // Dropped, it is cancelled.
        Why::Request(id) => drop(hub.team.take(&id)),
        Why::Reply(reply) => team::reply_home(hub, group, &speak.member, *reply),
        Why::Question { asked, .. } => {
            if let Some(hub) = hub.me() {
                work::ask_chat::unheard(&hub, &asked);
            } else {
                tracing::warn!(group, "a thread's question found no host to close it");
            }
        }
    }
}

/// `reports` go to `bot`'s own chat, each as a conclusion of its own (`team::conclusion::report_home`), and `group`
/// gets each task's line.
fn hand_home(hub: &Hub, bot: &str, group: &str, reports: Vec<Report>) {
    for report in reports {
        ended_line(hub, bot, group, &report);
        if team::conclusion::report_home(hub, bot, Some(group), &report) {
            work::reported(hub, bot, std::slice::from_ref(&report.task));
        }
        team::conversation::work_over(hub, bot, group, &report.outcome, report.access());
    }
}

/// The group's line with how `report`'s task ended, from `bot`, held as the report is. In a conversation the task may
/// also repeat what others had said to `bot`'s session, which handed it out.
fn ended_line(hub: &Hub, bot: &str, group: &str, report: &Report) {
    if report.stayed_done {
        return;
    }
    let Some(from) = super::chats::live(hub, group, bot) else { return };
    let (line, words) = match &report.outcome {
        Ok(text) => (super::work::Line::Done, text),
        Err(why) => (super::work::Line::Failed, why),
    };
    let mut held = report.access();
    if team::conversation::get(&hub.store, group).is_some() {
        let side = super::chats::id(group, bot);
        held = team::conversation::with_others(&hub.store, &side, team::Hold::message(held)).others;
    }
    super::work::ended(hub, bot, &from, &report.task, &report.title, line, Some((words, held)));
}

fn captured(hub: &Hub, why: &str, outcome: Outcome, fell_back: bool, asked: usize) {
    let properties = json!({"why": why, "outcome": outcome, "fellBack": fell_back, "asked": asked});
    analytics::capture(hub, Event::GroupSpoke, properties.as_object().cloned().unwrap_or_default());
}

/// What the member is asked to speak up about; `None` for a follow-up or request cancelled meanwhile.
fn asked(hub: &Hub, speak: &Speak) -> Result<Option<Asked>> {
    Ok(match &speak.why {
        Why::Reports(reports) => {
            let hops = reports.iter().map(|r| r.hops).max().unwrap_or(0);
            let access =
                reports.iter().fold(codync_network::Access::Allow, |acc, r| crate::access::stricter(acc, r.access()));
            let came: Vec<std::borrow::Cow<'_, str>> = reports
                .iter()
                .map(|r| {
                    if r.stayed_done {
                        std::borrow::Cow::Owned(work::report_words(r))
                    } else {
                        std::borrow::Cow::Borrowed(r.outcome.as_ref().unwrap_or_else(|why| why).as_str())
                    }
                })
                .collect();
            let mut asked = Asked::of(TurnKind::Report, Some(work::report_prompt(reports)), hops);
            asked.hold = team::Hold::message(access);
            asked.fallback = Some(came.join("\n\n")).filter(|text| !text.is_empty());
            asked.title = reports.last().map(|report| report.title.clone());
            asked.failed = reports.last().is_some_and(|report| report.outcome.is_err() && !report.stayed_done);
            Some(asked)
        }
        Why::FollowUp(id) => hub.routines.begin_follow_up(hub, &speak.member, id)?.map(Asked::follow_up),
        // A host going down starts none: it stays queued, and the next start sends it again.
        Why::Request(id) => (!hub.routines.stopping()).then(|| hub.team.begin(id)).flatten().map(|(prompt, hops)| {
            let mut asked = Asked::of(TurnKind::Request, Some(prompt), hops);
            asked.request = Some(id.clone());
            asked
        }),
        Why::Reply(reply) => {
            let prompt = team::reply_prompt(std::slice::from_ref(&**reply), reply.access(), team::Reads::Side);
            let mut asked = Asked::of(TurnKind::Reply, Some(prompt), reply.hops());
            asked.hold = reply.hold().of_answer();
            asked.fallback = Some(reply.words());
            asked.delivers = reply.entry().map(str::to_owned);
            Some(asked)
        }
        Why::Question { prompt, hops, hold, asked: question } => {
            let mut asked = Asked::of(TurnKind::Question, Some(prompt.clone()), *hops);
            asked.hold = *hold;
            asked.question = Some(question.clone());
            Some(asked)
        }
    })
}

/// Runs `speak`'s room turn in `lane` (epoch `epoch`): the member speaks, then who it @-mentioned answer once each.
pub(super) async fn run(
    hub: &Arc<Hub>,
    group_id: &str,
    lane: &Lane,
    epoch: u64,
    speak: Speak,
    asked: &mut HashMap<String, i64>,
) -> Result<()> {
    let group = super::group(hub, group_id)?;
    let Some(member) = members(hub, &group).into_iter().find(|m| m.id == speak.member) else {
        fall_back(hub, group_id, speak, Outcome::Left);
        return Ok(());
    };
    let what = match self::asked(hub, &speak) {
        Ok(Some(what)) => what,
        Ok(None) => return Ok(()),
        Err(error) => {
            captured(hub, speak.kind(), Outcome::Failed, false, 0);
            return Err(error);
        }
    };
    let follow_up = what.kind == TurnKind::FollowUp;
    let access = what.hold.without_row();
    let since = hub.store.messages_after(lane, 0, 1)?.last().map_or(0, |e| e.seq);
    let answer = ask_member(hub, &group, lane, epoch, &member, what, asked).await;
    if follow_up {
        hub.routines.end_follow_up(&member.id);
    }
    let outcome = match &answer {
        Ok(Answer::Spoke(_)) => Outcome::Spoke,
        Ok(Answer::Silent | Answer::Overdue(_)) => Outcome::Silent,
        Ok(Answer::Unheard) | Err(_) => Outcome::Failed,
    };
    let kind = speak.kind();
    match speak.why {
        // The turn's end settled it (`conversation::turn_ended`), unless it never got to run.
        Why::Request(id) if outcome == Outcome::Failed && !hub.routines.stopping() => {
            if let Some(request) = hub.team.take(&id) {
                request.fail(&team::no_reply::not_started("it couldn't answer"));
            }
        }
        Why::Reply(reply) if outcome == Outcome::Failed => {
            // A turn this stopping host left running in its shim isn't over: its end, on the next host, hands the answer on.
            let left = hub.is_stopping() && shim::left_running(&hub.store, &super::chats::id(group_id, &member.id));
            if !left {
                team::reply_home(hub, group_id, &member.id, *reply);
            }
        }
        // The turn's end answers it (`agent::bot`), however late, unless it never gets to run.
        Why::Question { asked, .. } => match answer {
            Ok(Answer::Overdue(late)) => {
                let host = hub.clone();
                tokio::spawn(async move {
                    if late.await.is_err() {
                        work::ask_chat::unheard(&host, &asked);
                    }
                });
                captured(hub, kind, outcome, false, 0);
                return Ok(());
            }
            _ if outcome == Outcome::Failed => work::ask_chat::unheard(hub, &asked),
            _ => {}
        },
        Why::Reports(reports) if group.conversation.is_some() => {
            // A successful silent turn also routes the original report or its explicit submission.
            let (host, bot, group) = (hub.clone(), member.id.clone(), group_id.to_owned());
            let settle = move |spoke: bool| {
                if spoke {
                    work::reported(&host, &bot, &task_ids(&reports));
                } else {
                    hand_home(&host, &bot, &group, reports);
                }
            };
            match answer {
                Ok(Answer::Overdue(late)) => {
                    tokio::spawn(async move { settle(matches!(late.await, Ok(Ok(_)))) });
                    captured(hub, kind, outcome, false, 0);
                    return Ok(());
                }
                _ => settle(matches!(answer, Ok(Answer::Spoke(_) | Answer::Silent))),
            }
        }
        Why::Reports(reports) => match &answer {
            // Its turn failed or never ran: it may never have seen them, so its own chat gets them.
            _ if outcome == Outcome::Failed => hand_home(hub, &member.id, group_id, reports),
            // It passed: the room still sees each task end. One overdue still answers in the room, late.
            Ok(Answer::Silent) => {
                for report in &reports {
                    ended_line(hub, &member.id, group_id, report);
                }
                work::reported(hub, &member.id, &task_ids(&reports));
            }
            _ => work::reported(hub, &member.id, &task_ids(&reports)),
        },
        // A reply is marked delivered by the member, when its turn starts: the room may stop waiting first.
        Why::Request(_) | Why::Reply(_) | Why::FollowUp(_) => {}
    }
    // A conversation's two sides don't pull each other in, and only the user's own messages there alert.
    if group.conversation.is_some() {
        captured(hub, kind, outcome, false, 0);
        return answer.map(drop);
    }
    let Ok(Answer::Spoke(text)) = answer else {
        let fell_back = outcome == Outcome::Failed && kind == Why::REPORT;
        captured(hub, kind, outcome, fell_back, 0);
        return answer.map(drop);
    };
    let (named, last) = answer_once(hub, &group, lane, epoch, &member, (since, access), asked).await?;
    captured(hub, kind, outcome, false, named);
    let source = if kind == Why::REPORT { AlertSource::Report } else { AlertSource::Unprompted };
    last.unwrap_or_else(|| Reply::of(&member, text)).alert(hub, group_id, source)
}

fn task_ids(reports: &[Report]) -> Vec<String> {
    reports.iter().map(|r| r.task.clone()).collect()
}
/// The members `speaker`'s words since `since` (a `seq`) @-mention answer once each, held to the group's limits; their
/// answers pull nobody else in. How many were asked, and the last reply.
async fn answer_once(
    hub: &Arc<Hub>,
    group: &BotConfig,
    lane: &Lane,
    epoch: u64,
    speaker: &BotConfig,
    (since, access): (i64, codync_network::Access),
    asked: &mut HashMap<String, i64>,
) -> Result<(usize, Option<Reply>)> {
    let members = members(hub, group);
    let said: Vec<_> = hub
        .store
        .messages_after(lane, since, super::HISTORY_LINES)?
        .into_iter()
        .filter(|e| e.kind == EntryKind::Agent.as_str() && e.data["author"] == speaker.id.as_str())
        .collect();
    let named: Vec<BotConfig> = super::cited(&members, &said, asked).into_iter().cloned().collect();
    if named.is_empty() {
        return Ok((0, None));
    }
    let (max_rounds, max_replies) =
        (group.limits.count(LimitKey::GroupRounds), group.limits.count(LimitKey::GroupReplies));
    if max_rounds.is_some_and(|max| max <= 1) {
        super::limited(hub, &group.id, lane, LimitKey::GroupRounds, 1);
        return Ok((0, None));
    }
    let (mut replies, mut last) = (1, None);
    for member in &named {
        if !hub.groups.current(lane, epoch) {
            break;
        }
        if max_replies.is_some_and(|max| replies >= max) {
            super::limited(hub, &group.id, lane, LimitKey::GroupReplies, replies);
            break;
        }
        let mut mentioned = Asked::mentioned();
        mentioned.hold = team::Hold::message(access);
        if let Answer::Spoke(text) = ask_member(hub, group, lane, epoch, member, mentioned, asked).await? {
            replies += 1;
            last = Some(Reply::of(member, text));
        }
    }
    Ok((named.len(), last))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reports that waited for the same turn are named by the newest, so how it ended is the newest's too.
    #[tokio::test]
    async fn reports_read_in_one_turn_failed_when_the_newest_did() {
        let hub = crate::chat::calls::context::tests::hub();
        let report = |outcome: Result<&str, &str>| Report {
            task: "task".into(),
            title: "Export".into(),
            outcome: outcome.map(Into::into).map_err(Into::into),
            hops: 0,
            worktree: None,
            told: vec![],
            level: None,
            stayed_done: false,
        };
        let (done, cut) = (Ok("exported"), Err("its agent stopped"));
        for (outcomes, failed) in
            [(vec![done], false), (vec![cut], true), (vec![cut, done], false), (vec![done, cut], true)]
        {
            let why = Why::Reports(outcomes.iter().map(|outcome| report(*outcome)).collect());
            let asked = asked(&hub, &Speak { member: "a".into(), why }).expect("read").expect("a turn");
            assert_eq!(asked.failed, failed, "{outcomes:?}");
        }
        let mut stayed = report(Err("folder /gone does not exist"));
        stayed.stayed_done = true;
        let asked =
            asked(&hub, &Speak { member: "a".into(), why: Why::Reports(vec![stayed]) }).expect("read").expect("a turn");
        assert!(!asked.failed, "a failed resume of a done task does not mark the card failed");
        assert!(asked.fallback.as_deref().is_some_and(|s| s.contains("/gone") && s.contains("still done")));
    }
}
