//! What holds a round ([`Levels`]).

use crate::access::{holding, stricter};
use codync_network::Access;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The strictest that was said or read in a round, apart by where it came from: what was asked there, by where it was
/// asked from (`Question::place`), an answer's own words, by the page they were given on, and everybody else's (what
/// others had said on the way to an answer, a report) together. All of it holds each turn there. An answer goes back at
/// the rest of what came from where it goes ([`Self::besides`]): whoever asked has said that already. The rules between
/// the page's two sides are no part of it: every turn reads them as they are then.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(transparent)]
pub struct Levels(BTreeMap<String, Access>);

/// Words from no place that anything goes back to: none is called this.
const OTHERS: &str = "";

impl Levels {
    /// Words held to `level` that go back nowhere.
    pub fn of_others(level: Access) -> Self {
        Self::from(OTHERS, level)
    }

    /// Words from `place`, held to `level`.
    pub fn from(place: &str, level: Access) -> Self {
        let level = holding(level);
        Self(level.is_ceiling().then(|| (place.to_owned(), level)).into_iter().collect())
    }

    /// Holds as strictly as `more` too.
    pub fn join(&mut self, more: &Self) {
        for (place, level) in &more.0 {
            let held = self.0.entry(place.clone()).or_default();
            *held = stricter(*held, *level);
        }
    }

    /// What holds a turn there.
    pub fn strictest(&self) -> Access {
        self.0.values().copied().fold(Access::Allow, stricter)
    }

    /// The strictest of it that didn't come from `place`.
    pub fn besides(&self, place: &str) -> Access {
        self.others_than(|from| from == place)
    }

    /// The strictest of it that came from none of the places that are `theirs`.
    pub fn others_than(&self, theirs: impl Fn(&str) -> bool) -> Access {
        self.0.iter().filter(|(from, _)| !theirs(from)).map(|(_, level)| *level).fold(Access::Allow, stricter)
    }

    /// As much of it as a turn held to `level` may read.
    pub fn read_at(&self, level: Access) -> Self {
        let mut read = Self::default();
        for (place, held) in &self.0 {
            read.join(&Self::from(place, level.min(*held)));
        }
        read
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_held_by_all_but_what_was_asked_from_the_same_place() {
        let mut round = Levels::default();
        assert_eq!((round.strictest(), round.besides("p")), (Access::Allow, Access::Allow));
        round.join(&Levels::from("p", Access::Auto));
        round.join(&Levels::from("p", Access::Allow));
        assert_eq!(
            (round.strictest(), round.besides("p"), round.besides("q")),
            (Access::Auto, Access::Allow, Access::Auto)
        );
        // The same level from elsewhere is told apart from its own.
        round.join(&Levels::from("q", Access::Auto));
        assert_eq!((round.besides("p"), round.besides("q")), (Access::Auto, Access::Auto));
        round.join(&Levels::of_others(Access::Deny));
        assert_eq!(
            (round.besides("p"), round.besides("q"), round.strictest()),
            (Access::Ask, Access::Ask, Access::Ask)
        );
        assert_eq!(Levels::of_others(Access::Allow), Levels::default(), "what is free holds nothing");
    }

    #[test]
    fn words_of_several_places_may_be_one_partys() {
        let mut round = Levels::from("asked them", Access::Ask);
        round.join(&Levels::from("they asked", Access::Auto));
        let theirs = |place: &str| place.contains("the");
        assert_eq!(round.others_than(theirs), Access::Allow);
        round.join(&Levels::from("somebody else", Access::Auto));
        assert_eq!(round.others_than(theirs), Access::Auto);
        // What goes back nowhere is nobody's in particular.
        let mut round = Levels::from("they asked", Access::Auto);
        round.join(&Levels::of_others(Access::Ask));
        assert_eq!(round.others_than(theirs), Access::Ask);
    }

    #[test]
    fn a_turn_takes_on_no_more_than_it_may_read() {
        let mut round = Levels::from("p", Access::Auto);
        round.join(&Levels::of_others(Access::Ask));
        let mut auto = Levels::from("p", Access::Auto);
        auto.join(&Levels::of_others(Access::Auto));
        assert_eq!(round.read_at(Access::Auto), auto);
        assert_eq!(round.read_at(Access::Ask), round);
        assert_eq!(round.read_at(Access::Allow), Levels::default());
    }
}
