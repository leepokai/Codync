//! A side's turn on its page of two sides (`chat::rounds`): noted there as it begins, and kept with its agent across a
//! host restart, since its round says what it is for and hears its end whichever host runs it.
use super::{Actor, Inflight};
use crate::access::Level;
use crate::agent::shim::Unkept;
use crate::chat::group::{GroupTurn, chats};
use crate::chat::rounds;
use crate::chat::team::{Hold, conversation};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SideTurn {
    /// What it is for, by its word (`Cause::word`): its round has the rest.
    pub why: String,
    pub page: String,
    /// What holds it: what it read there, all of that together with its conversation's rules, and this computer's own
    /// row.
    read: Level,
    carried: Level,
    row: Level,
    started: i64,
}

impl SideTurn {
    /// What its round doesn't say of it.
    pub(super) fn mark(&self) -> Inflight {
        Inflight { started: self.started, follow_up: None, hold: None, own_row: false, hops: 0 }
    }
}

impl Actor {
    /// The agent has the prompt of a turn on a page: its round says so from now on (`rounds::started`).
    pub(super) fn page_turn_began(&mut self) {
        let side = self.side().to_owned();
        if let Some(turn) = self.active_group.as_mut() {
            rounds::started(&self.hub, turn, &side);
        }
    }

    /// Whether the running turn is a side's on its page, which the next host can take over with its agent. Checked on
    /// every output chunk.
    pub(super) fn on_page(&self) -> bool {
        self.active_group.as_ref().and_then(|turn| turn.page.as_ref()).is_some_and(rounds::Turn::has_begun)
    }

    pub(super) fn side_turn(&self) -> Option<SideTurn> {
        let turn = self.active_group.as_ref()?;
        let page = turn.page.as_ref().filter(|page| page.has_begun())?;
        let held = self.hub.ceilings.held(&self.cfg.id);
        Some(SideTurn {
            why: page.cause().word().to_owned(),
            page: turn.lane.chat.clone(),
            read: Level::of(turn.asked.hold.without_row()),
            carried: Level::of(held.without_row()),
            row: Level::of(held.row),
            started: self.hub.runtime(&self.cfg.id).started_at?,
        })
    }

    /// The turn `saved` as its round takes it up again, and what holds it: as strictly as when it was kept, or its
    /// agent, whose session is in the mode it had then, can't go on with it.
    pub(super) fn restore_side(&self, saved: &SideTurn) -> Result<(GroupTurn, Hold), Unkept> {
        let talk = conversation::get(&self.hub.store, &saved.page).ok_or(Unkept::NoMark)?;
        if !self.cfg.is_group_chat() || chats::group_of(&self.hub, &self.cfg, &saved.page).is_none() {
            return Err(Unkept::NotResumed);
        }
        let read = Hold::message(saved.read.ceiling());
        let now = conversation::hold(&self.hub, &talk, self.side()).joined(read);
        if now.without_row() != saved.carried.ceiling() || now.row != saved.row.ceiling() {
            return Err(Unkept::RowLowered);
        }
        let mut turn = rounds::taken_over(&self.hub, &saved.page, self.side()).ok_or(Unkept::NotResumed)?;
        turn.asked.hold = read;
        Ok((turn, now))
    }
}
