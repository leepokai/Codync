//! Only turns on a local bot's `send_message` request have both a durable destination and a sender whose wait can
//! be rebuilt.
use super::{Actor, Inflight};
use crate::access::Level;
use crate::agent::shim::Unkept;
use crate::chat::group::{Asked, GroupTurn, TurnKind, chats};
use crate::chat::team::{Hold, conversation};
use crate::store::Lane;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub(crate) enum Delivery {
    Request(String),
    Reply(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SideTurn {
    pub delivery: Delivery,
    pub group: String,
    hops: u8,
    shown: i64,
    read: Level,
    carried: Level,
    row: Level,
    started: i64,
    /// `Asked::fallback`: what the chat that asked gets when the turn submits nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fallback: Option<String>,
}

impl SideTurn {
    pub(super) fn mark(&self) -> Inflight {
        Inflight { started: self.started, follow_up: None, hold: None, own_row: false }
    }
}

impl Actor {
    /// Checked on every output chunk. Only the flush needs a snapshot of the hold and runtime.
    pub(super) fn local_delivery(&self) -> Option<(&GroupTurn, &str)> {
        let turn = self.active_group.as_ref().filter(|t| t.local_conversation)?;
        let id = match turn.asked.kind {
            TurnKind::Request => turn.asked.request.as_deref()?,
            TurnKind::Reply => turn.asked.delivers.as_deref()?,
            _ => return None,
        };
        Some((turn, id))
    }

    pub(super) fn side_turn(&self) -> Option<SideTurn> {
        let (turn, id) = self.local_delivery()?;
        let delivery = if turn.asked.kind == TurnKind::Request {
            Delivery::Request(id.to_owned())
        } else {
            Delivery::Reply(id.to_owned())
        };
        let held = self.hub.ceilings.held(&self.cfg.id);
        Some(SideTurn {
            delivery,
            group: turn.lane.chat.clone(),
            hops: turn.asked.hops,
            shown: turn.shown,
            read: Level::of(turn.asked.hold.without_row()),
            carried: Level::of(held.without_row()),
            row: Level::of(held.row),
            started: self.hub.runtime(&self.cfg.id).started_at?,
            fallback: turn.asked.fallback.clone(),
        })
    }

    pub(super) fn restore_side(&self, saved: &SideTurn) -> Result<(GroupTurn, Hold), Unkept> {
        let talk = conversation::get(&self.hub.store, &saved.group).ok_or(Unkept::NoMark)?;
        if talk.conversation.as_ref().is_none_or(|c| c.peer.is_some())
            || !self.cfg.is_group_chat()
            || chats::group_of(&self.hub, &self.cfg, &saved.group).is_none()
            || !crate::access::local_level(&self.hub.store).sends()
        {
            return Err(Unkept::NotResumed);
        }
        // What others said to its session is kept apart (`conversation::with_others`).
        let read = Hold::of_side(saved.read.ceiling());
        let now = conversation::hold(&self.hub, &talk, self.side()).joined(read);
        if now.without_row() != saved.carried.ceiling() || now.row != saved.row.ceiling() {
            return Err(Unkept::RowLowered);
        }
        let (kind, request, delivers) = match &saved.delivery {
            Delivery::Request(id) if self.hub.team.is_open(id) => (TurnKind::Request, Some(id.clone()), None),
            Delivery::Request(_) => return Err(Unkept::NotResumed),
            Delivery::Reply(id) => (TurnKind::Reply, None, Some(id.clone())),
        };
        let asked = Asked {
            kind,
            request,
            delivers,
            hold: read,
            hops: saved.hops,
            lead: None,
            fallback: saved.fallback.clone(),
            title: None,
            failed: false,
            question: None,
        };
        // The old room waiter ended with the host. complete_group routes the result through the rebuilt request.
        Ok((
            GroupTurn {
                lane: Lane::main(&saved.group),
                asked,
                shown: saved.shown,
                local_conversation: true,
                prompt: String::new(),
                epoch: 0,
                fresh: false,
                reply: tokio::sync::oneshot::channel().0,
                answers: vec![],
            },
            conversation::with_others(&self.hub.store, &self.cfg.id, now),
        ))
    }
}
