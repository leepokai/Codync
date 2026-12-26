//! The user's own limits on a group (its settings, off by default): how often its members speak before the user writes
//! again (`groupReplies`), and how many questions deep they go there (`groupRounds`). A turn that answers one of the
//! user's messages, a question asked there or its answers needs a place under the first; one that brings something of
//! the member's own (a report, a follow-up, the user's choice on a card) is counted, never refused.

use super::ask::{self, End};
use super::{Due, turn, watch};
use crate::agent::bot::NoticeStyle;
use crate::analytics::{self, Event};
use crate::chat::team::{conclusion, conversation};
use crate::hub::Hub;
use crate::store::rounds::{Cause, ForHome, Reason, Stands};
use crate::store::{EntryKind, Lane, LimitKey};
use anyhow::{Result, bail};
use serde_json::json;

/// How many replies the user's limit on a group leaves until they write again.
pub(super) struct Replies {
    pub left: usize,
    pub max: usize,
}

/// The limit on `page`'s replies, where the user set one.
pub(super) fn replies(hub: &Hub, page: &str) -> Option<Replies> {
    let max = conversation::get(&hub.store, page)?.limits.count(LimitKey::GroupReplies)?;
    let so_far = hub.store.open_round(page).ok().flatten().map_or(0, |round| round.replies);
    Some(Replies { left: max.saturating_sub(usize::try_from(so_far).unwrap_or(usize::MAX)), max })
}

/// The limit of `max` replies leaves `due` no turn: what each was for ends, and `page` says so once.
pub(super) fn left_out(hub: &Hub, page: &str, due: Vec<Due>, max: usize) {
    reached(hub, page, LimitKey::GroupReplies, max);
    for due in due {
        super::panel::never_went(hub, page, &due.side, &due.words, Stands::LeftOut);
        if due.why == Cause::Answers {
            // They are said there, where everybody reads them, but for what its own chat or thread waits for.
            for question in ask::unread(hub, page, &due.side, due.question.as_deref()) {
                if question.for_home == ForHome::No {
                    ask::heard(hub, &question.id);
                } else {
                    conclusion::answer_home(hub, &due.side, &question);
                }
            }
        }
        // interface-text-ok: the bot that asked reads it
        let end = End::failed(Reason::Limited, "The user's limit on replies in this group was reached first.");
        turn::comes_to_nothing(hub, page, &due.side, &due.why, due.question.as_deref(), true, &end);
        if let Some(looks) = due.why.looks().filter(|_| due.question.is_none()) {
            watch::went_nowhere(hub, page, &due.side, looks);
            watch::over(hub, page, &due.side);
        }
    }
}

/// Refuses a question on `page` that would be the `depth`th in a row, where the user's limit on rounds is lower.
pub(super) fn deep(hub: &Hub, page: &str, depth: u32) -> Result<()> {
    let max = conversation::get(&hub.store, page).and_then(|page| page.limits.count(LimitKey::GroupRounds));
    let Some(max) = max.filter(|max| usize::try_from(depth).unwrap_or(usize::MAX) > *max) else { return Ok(()) };
    reached(hub, page, LimitKey::GroupRounds, max);
    // interface-text-ok: the bot that asked reads it
    bail!("the user lets this group go {max} rounds and this would be one more: say what you have, nothing was asked")
}

/// `page` stopped at the user's `limit` with somebody still to speak: it says so once until they write again, and that
/// counts.
fn reached(hub: &Hub, page: &str, limit: LimitKey, at: usize) {
    let said = {
        let _pages = hub.rounds.locked();
        hub.change_rounds(|c| {
            let Some(mut round) = c.open_round(page)?.filter(|round| !round.limited) else { return Ok(false) };
            let text = match limit {
                LimitKey::GroupRounds => {
                    format!("The room stopped after {at} rounds, its limit in the group's settings.")
                }
                _ => format!("The room stopped after {at} replies, its limit in the group's settings."),
            };
            let data = json!({"text": text, "style": NoticeStyle::Info});
            c.add(&Lane::main(page), EntryKind::Notice, c.max_turn(page)?, &data)?;
            round.limited = true;
            c.save_round(&round)?;
            Ok(true)
        })
    };
    match said {
        Ok(true) => {
            let properties = json!({"limit": limit, "at": at});
            analytics::capture(hub, Event::GroupTurnLimited, properties.as_object().cloned().unwrap_or_default());
        }
        Ok(false) => {}
        Err(error) => tracing::warn!(page, error = format!("{error:#}"), "couldn't say that a limit was reached"),
    }
}
