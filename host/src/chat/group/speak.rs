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
//! to the member's own chat too. All of that also for one whose turn the room stopped waiting for, once that is over.
//! What went wrong before the user has a task start over, and whatever one they remove came to, is told nowhere any
//! more. A follow-up whose member left the group runs in its own chat.

use super::{Answer, Asked, Reply, TurnKind, ask_member, members};
use crate::analytics::{self, Event};
use crate::chat::team;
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

    /// Without the reports its member's box has no more ([`work::unread`]): the user had their task start over, or
    /// removed it, while this waited. `None` when that leaves nothing to say.
    fn still_to_say(self, hub: &Hub) -> Option<Self> {
        let Why::Reports(reports) = &self.why else { return Some(self) };
        let reports = work::unread(&hub.store, &self.member, reports);
        (!reports.is_empty()).then_some(Self { why: Why::Reports(reports), ..self })
    }

    /// `group_spoke`'s `why`.
    const fn kind(&self) -> &'static str {
        match self.why {
            Why::Reports(_) => Why::REPORT,
            Why::FollowUp(_) => "followUp",
        }
    }
}

/// How a member's speaking up went (`group_spoke`'s `outcome`).
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Outcome {
    /// It said something to the room.
    Spoke,
    /// It passed.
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
/// task's line; its follow-up runs in the member's own chat when it left the group, else it is cancelled.
fn fall_back(hub: &Hub, group: &str, speak: Speak, outcome: Outcome) {
    let Some(speak) = speak.still_to_say(hub) else { return };
    let home = outcome == Outcome::Left || matches!(speak.why, Why::Reports(_));
    captured(hub, speak.kind(), outcome, home, 0);
    match speak.why {
        Why::Reports(reports) => hand_home(hub, &speak.member, group, &reports),
        Why::FollowUp(id) if outcome == Outcome::Left => hub.routines.hand_follow_up(hub, &speak.member, &id),
        Why::FollowUp(id) => hub.routines.drop_group_follow_up(hub, &id),
    }
}

/// `reports` go to `bot`'s own chat, each as a conclusion of its own (`team::conclusion::report_home`), and `group`
/// gets each task's line.
pub(in crate::chat) fn hand_home(hub: &Hub, bot: &str, group: &str, reports: &[Report]) {
    for report in reports {
        ended_line(hub, bot, group, report);
        team::conclusion::report_home(hub, bot, Some(group), report);
    }
}

/// The group's line with how `report`'s task ended, from `bot`.
fn ended_line(hub: &Hub, bot: &str, group: &str, report: &Report) {
    if report.stayed_done {
        return;
    }
    let Some(from) = super::chats::live(hub, group, bot) else { return };
    let (line, words) = match &report.outcome {
        Ok(text) => (super::work::Line::Done, text),
        Err(why) => (super::work::Line::Failed, why),
    };
    super::work::ended(hub, bot, &from, &report.task, &report.title, line, Some((words, report.access())));
}

fn captured(hub: &Hub, why: &str, outcome: Outcome, fell_back: bool, asked: usize) {
    let properties = json!({"why": why, "outcome": outcome, "fellBack": fell_back, "asked": asked});
    analytics::capture(hub, Event::GroupSpoke, properties.as_object().cloned().unwrap_or_default());
}

/// What the member is asked to speak up about in `chat`, its own there; `None` for a follow-up cancelled meanwhile.
fn asked(hub: &Hub, chat: &str, speak: &Speak) -> Result<Option<Asked>> {
    Ok(match &speak.why {
        Why::Reports(reports) => {
            let hops = reports.iter().map(|r| r.hops).max().unwrap_or(0);
            let access =
                reports.iter().fold(codync_network::Access::Allow, |acc, r| crate::access::stricter(acc, r.access()));
            let mut asked = Asked::of(TurnKind::Report, Some(work::report_prompt(reports)), hops);
            asked.hold = team::Hold::message(access);
            Some(asked)
        }
        Why::FollowUp(id) => hub.routines.begin_follow_up(hub, chat, id)?.map(Asked::follow_up),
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
    let Some(speak) = speak.still_to_say(hub) else { return Ok(()) };
    let chat = super::chats::id(group_id, &member.id);
    let what = match self::asked(hub, &chat, &speak) {
        Ok(Some(what)) => what,
        Ok(None) => return Ok(()),
        Err(error) => {
            captured(hub, speak.kind(), Outcome::Failed, false, 0);
            return Err(error);
        }
    };
    let (access, hops) = (what.hold.without_row(), what.hops);
    let since = hub.store.messages_after(lane, 0, 1)?.last().map_or(0, |e| e.seq);
    let kind = speak.kind();
    let text = match ask_member(hub, &group, lane, epoch, &member, what, asked).await {
        Ok(Answer::Spoke(text)) => text,
        // The room stopped waiting, its member didn't: how it went is known once its turn is over, or never came.
        Ok(Answer::Overdue(late)) => {
            let (hub, group) = (hub.clone(), group_id.to_owned());
            tokio::spawn(async move {
                let outcome = match late.await {
                    Ok(Ok(Some(_))) => Outcome::Spoke,
                    Ok(Ok(None)) => Outcome::Silent,
                    Ok(Err(_)) | Err(_) => Outcome::Failed,
                };
                let fell_back = settled(&hub, &group, &speak, outcome);
                captured(&hub, kind, outcome, fell_back, 0);
            });
            return Ok(());
        }
        unspoken => {
            let outcome = if matches!(unspoken, Ok(Answer::Silent)) { Outcome::Silent } else { Outcome::Failed };
            let fell_back = settled(hub, group_id, &speak, outcome);
            captured(hub, kind, outcome, fell_back, 0);
            return unspoken.map(drop);
        }
    };
    settled(hub, group_id, &speak, Outcome::Spoke);
    let (named, last) = answer_once(hub, &group, lane, epoch, &member, (since, access, hops), asked).await?;
    captured(hub, kind, Outcome::Spoke, false, named);
    let source = if kind == Why::REPORT { AlertSource::Report } else { AlertSource::Unprompted };
    last.unwrap_or_else(|| Reply::of(&member, text)).alert(hub, group_id, source)
}

/// The turn `speak` had in `group` is over, as `outcome` says, and with it the reports it was about, but for those
/// taken back meanwhile. Whether they went to the member's own chat.
fn settled(hub: &Hub, group: &str, speak: &Speak, outcome: Outcome) -> bool {
    let Why::Reports(reports) = &speak.why else { return false };
    let reports = work::unread(&hub.store, &speak.member, reports);
    // Its turn failed or never ran: it may never have seen them.
    if outcome == Outcome::Failed {
        hand_home(hub, &speak.member, group, &reports);
        return !reports.is_empty();
    }
    // It passed: the room still sees each task end.
    if outcome == Outcome::Silent {
        for report in &reports {
            ended_line(hub, &speak.member, group, report);
        }
    }
    work::reported(hub, &speak.member, &reports);
    false
}

/// The members `speaker`'s words since `since` (a `seq`) @-mention answer once each, held to the group's limits; their
/// answers pull nobody else in. `access`, `hops`: what held the speaker's turn, and how far into its chain it was. How
/// many were asked, and the last reply.
async fn answer_once(
    hub: &Arc<Hub>,
    group: &BotConfig,
    lane: &Lane,
    epoch: u64,
    speaker: &BotConfig,
    (since, access, hops): (i64, codync_network::Access, u8),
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
        let mut mentioned = Asked::mentioned(hops);
        mentioned.hold = team::Hold::message(access);
        if let Answer::Spoke(text) = ask_member(hub, group, lane, epoch, member, mentioned, asked).await? {
            replies += 1;
            last = Some(Reply::of(member, text));
        }
    }
    Ok((named.len(), last))
}
