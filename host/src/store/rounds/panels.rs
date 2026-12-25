//! Who answers a message of the user's on a page (docs/features/groups-and-replies.md#who-answers): kept with its round
//! in the write that saves the message, so a host that stops anywhere finds who hasn't answered yet.

use super::{Change, Round, RoundState};
use crate::LockExt;
use crate::store::Store;
use anyhow::Result;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

/// Those who answer one message of the user's.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Panel {
    /// The message, and its place on the page (its `seq`).
    pub words: String,
    pub seq: i64,
    pub picked: Picked,
    /// Those asked so far, the one that goes last at the end.
    pub seats: Vec<Seat>,
    /// Who goes last and reads what the others said, who answer at the same time and don't see each other's answers.
    /// None where one answers by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    /// Who takes it, in order, when the one asked passes or fails. Only where the user named nobody.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub then: Vec<String>,
}

/// How whoever answers was picked.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Picked {
    /// The user named nobody.
    Nobody,
    Named,
    /// `@all`.
    Everyone,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Seat {
    pub side: String,
    pub stands: Stands,
}

/// What one of them made of it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Stands {
    /// Its turn is still to come, or under way.
    Waits,
    /// It said something, reacted, or went to ask or work for it.
    Answered,
    /// It had nothing to add.
    Passed,
    Failed,
    /// The user's limit on a group's replies left no turn for it.
    LeftOut,
}

impl Panel {
    pub fn new(words: String, seq: i64, picked: Picked, seats: &[String], then: Vec<String>) -> Self {
        let last = seats.last().filter(|_| seats.len() > 1).cloned();
        let seats = seats.iter().map(|side| Seat { side: side.clone(), stands: Stands::Waits }).collect();
        Self { words, seq, picked, seats, last, then }
    }

    /// Whether `side` answers at the same time as others, without seeing what they say.
    pub fn is_apart(&self, side: &str) -> bool {
        self.last.as_deref().is_some_and(|last| last != side)
    }

    /// Everybody asked had their turn.
    pub fn is_over(&self) -> bool {
        self.seats.iter().all(|seat| seat.stands != Stands::Waits)
    }

    /// The others that were asked, but for `side`.
    pub fn others<'a>(&'a self, side: &'a str) -> impl Iterator<Item = &'a Seat> {
        self.seats.iter().filter(move |seat| seat.side != side)
    }
}

impl Round {
    /// Who answers the user's message `words`.
    pub fn panel(&self, words: &str) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.words == words)
    }
}

/// What followed once somebody had their turn on the user's messages.
#[derive(Default)]
pub struct Seated {
    /// Who takes the message now instead, by the message.
    pub next: Vec<(String, String)>,
    /// The messages that everybody asked has answered now, or let go.
    pub over: Vec<Panel>,
}

/// What a client shows of who answers on a page.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Answering {
    pub bot: String,
    /// Its turn runs; else it is still to come.
    pub working: bool,
    /// It goes last and reads the others' answers.
    pub sums_up: bool,
}

impl Round {
    /// Who has a turn here now or is still to answer the user, in the order they were asked.
    pub fn answering(&self) -> Vec<Answering> {
        if self.state != RoundState::Open {
            return Vec::new();
        }
        let works = |side: &str| self.sides.get(side).is_some_and(|state| state.turn.is_some());
        let mut all: Vec<Answering> = Vec::new();
        for panel in &self.panels {
            for seat in panel.seats.iter().filter(|seat| seat.stands == Stands::Waits) {
                let sums_up = panel.last.as_ref() == Some(&seat.side);
                match all.iter_mut().find(|one| one.bot == seat.side) {
                    Some(one) => one.sums_up |= sums_up,
                    None => all.push(Answering { bot: seat.side.clone(), working: works(&seat.side), sums_up }),
                }
            }
        }
        for side in self.sides.keys().filter(|side| works(side)) {
            if !all.iter().any(|one| one.bot == *side) {
                all.push(Answering { bot: side.clone(), working: true, sums_up: false });
            }
        }
        all
    }
}

impl Store {
    /// Who spoke last on `page`: said something there, or reacted.
    pub fn spoke_last(&self, page: &str) -> Result<Option<String>> {
        let c = self.db.locked();
        let sql = "SELECT json_extract(data, '$.spoke') FROM rounds
             WHERE page = ?1 AND json_extract(data, '$.spoke') IS NOT NULL ORDER BY n DESC LIMIT 1";
        if let Some(side) = c.query_row(sql, [page], |r| r.get(0)).optional()? {
            return Ok(Some(side));
        }
        // Nobody has since the page has rounds.
        let sql = "SELECT json_extract(data, '$.author') FROM entries WHERE bot_id = ?1 AND kind = 'agent'
             AND json_extract(data, '$.final') = 1 AND json_extract(data, '$.author') IS NOT NULL
             AND json_extract(data, '$.groupTask') IS NULL ORDER BY seq DESC LIMIT 1";
        Ok(c.query_row(sql, [page], |r| r.get(0)).optional()?)
    }
}

impl Change<'_> {
    /// `side`'s turn on the user's messages `words` in round `n` of `page` is over, as `stands` says. Where it had
    /// nothing for one that named nobody, the next one takes that, unless the round is over; `there` says who still is.
    pub fn seated(
        &mut self,
        (page, n): (&str, i64),
        side: &str,
        words: &[String],
        stands: Stands,
        there: impl Fn(&str) -> bool,
    ) -> Result<Seated> {
        let mut seated = Seated::default();
        let Some(mut round) = self.round(page, n)?.filter(|_| !words.is_empty()) else { return Ok(seated) };
        let open = round.state == RoundState::Open;
        let mut changed = false;
        for panel in round.panels.iter_mut().filter(|panel| words.contains(&panel.words)) {
            let seat = panel.seats.iter_mut().find(|seat| seat.side == side && seat.stands == Stands::Waits);
            let Some(seat) = seat else { continue };
            seat.stands = stands;
            changed = true;
            if open && matches!(stands, Stands::Passed | Stands::Failed) {
                panel.then.retain(|next| there(next));
                if !panel.then.is_empty() {
                    let next = panel.then.remove(0);
                    panel.seats.push(Seat { side: next.clone(), stands: Stands::Waits });
                    seated.next.push((panel.words.clone(), next));
                }
            }
            if open && panel.is_over() {
                seated.over.push(panel.clone());
            }
        }
        if changed {
            self.save_round(&round)?;
        }
        Ok(seated)
    }
}
