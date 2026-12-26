//! How far held words hold whoever reads them, apart by whose they are ([`Levels`]).

use crate::access::{holding, stricter};
use codync_network::Access;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The strictest of the words said or read in a round, apart by where whoever said them did: what an outside party said,
/// by its page (as the rules hold that one); what was asked from no page, by where it was asked from
/// (`rounds::place`); what is nobody's in particular (a report, what others had told whoever wrote a letter) together. All
/// of it holds each turn there. Words keep whose they are wherever they are sent on, so an answer adds nothing where all
/// of it came from ([`Self::besides`]), and an agent that nothing can hold hears no words but its own
/// ([`Self::others_than`]). The rules between a page's two sides are no part of it: every turn reads them as they are then.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(transparent)]
pub struct Levels(BTreeMap<String, Access>);

/// Words that are nobody's in particular: no place is called this.
const OTHERS: &str = "";

impl Levels {
    /// Words held to `level` that are nobody's in particular.
    pub fn of_others(level: Access) -> Self {
        Self::from(OTHERS, level)
    }

    /// Words said at `place`, held to `level`.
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

    /// [`Self::join`], for one just made.
    pub fn with(mut self, more: &Self) -> Self {
        self.join(more);
        self
    }

    /// What holds a turn there.
    pub fn strictest(&self) -> Access {
        self.others_than(|_| false)
    }

    /// All of it but what was said at `place`.
    pub fn besides(&self, place: &str) -> Self {
        let mut rest = self.clone();
        rest.0.remove(place);
        rest
    }

    /// The strictest of it that was said at none of the places that are `theirs`.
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
    fn an_answer_is_held_by_all_but_what_was_said_where_it_goes() {
        let mut round = Levels::default();
        assert_eq!((round.strictest(), round.besides("p")), (Access::Allow, Levels::default()));
        round.join(&Levels::from("p", Access::Auto));
        round.join(&Levels::from("p", Access::Allow));
        assert_eq!((round.strictest(), round.besides("p")), (Access::Auto, Levels::default()));
        assert_eq!(round.besides("q"), Levels::from("p", Access::Auto), "whose the rest is goes with it");
        // The same level from elsewhere is told apart from its own.
        round.join(&Levels::from("q", Access::Auto));
        assert_eq!(round.besides("p"), Levels::from("q", Access::Auto));
        round.join(&Levels::of_others(Access::Deny));
        let rest = Levels::from("q", Access::Auto).with(&Levels::of_others(Access::Ask));
        assert_eq!((round.besides("p"), round.strictest()), (rest, Access::Ask));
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
        // What is nobody's in particular is never theirs.
        let round = Levels::from("they asked", Access::Auto).with(&Levels::of_others(Access::Ask));
        assert_eq!(round.others_than(theirs), Access::Ask);
    }

    #[test]
    fn a_turn_takes_on_no_more_than_it_may_read() {
        let round = Levels::from("p", Access::Auto).with(&Levels::of_others(Access::Ask));
        let auto = Levels::from("p", Access::Auto).with(&Levels::of_others(Access::Auto));
        assert_eq!(round.read_at(Access::Auto), auto);
        assert_eq!(round.read_at(Access::Ask), round);
        assert_eq!(round.read_at(Access::Allow), Levels::default());
    }
}
