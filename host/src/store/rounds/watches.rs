//! What the watchdog has a side look at (docs/features/work.md#watchdog), and what its home hears of that. A look is part
//! of its round until that is over, so whatever becomes of the turn that has it, somebody is told or it was fine.

use super::{Said, SideState};
use codync_network::Access;
use serde::{Deserialize, Serialize};

/// A turn that looks stuck.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Stuck {
    pub turn: StuckTurn,
    /// What its side is called where it is looked at: a task's title, or a name.
    pub name: String,
    /// What shows it, in words for the agent that looks.
    pub evidence: String,
    /// The level its words are held to: the evidence may repeat them.
    #[serde(default)]
    pub level: Access,
    /// How far into its chain it is, which what the look has go on carries on.
    #[serde(default)]
    pub hops: u8,
    /// Something was done about it before.
    #[serde(default)]
    pub tried: bool,
}

/// Whose turn it is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "of")]
pub enum StuckTurn {
    /// A thread's, on task `task`.
    #[serde(rename_all = "camelCase")]
    Work { task: String, thread: String },
    /// A fork's, on question `question`.
    #[serde(rename_all = "camelCase")]
    Answer { question: String },
}

/// A look a side has, or had, at a turn that seems stuck.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub stuck: Stuck,
    #[serde(default)]
    pub look: Look,
    /// It stopped the work, or changed what it is.
    #[serde(default)]
    pub acted: bool,
    /// The questions its turns asked: it goes on with their answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<String>,
    /// What has it go on now, after its first turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes_on: Option<GoesOn>,
}

/// What a look goes on with.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GoesOn {
    /// A turn reads what it asked.
    Answers,
    /// Its agent runs something in the background still, or the turn that tells of that runs.
    Background,
}

/// How far a look came.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "is", content = "of")]
pub enum Look {
    /// Its turn is still to come, or runs.
    #[default]
    ToCome,
    /// Its turn never ran, failed, or ended without a word: why, where that is known.
    Failed(Option<String>),
    /// It said that nothing is wrong.
    Fine,
    /// What it said last.
    Said(Said),
}

/// What a home hears of a look whose fork handed it nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Unsaid {
    /// Its fork's last words.
    Words(Said),
    /// Its fork did something about it, or did before, and said no more.
    Acted,
    /// Nobody looked: why, where that is known.
    Failed(Option<String>),
}

impl Watch {
    /// What its home has to hear as the round ends. None when all is well.
    pub fn unsaid(self) -> Option<Unsaid> {
        match self.look {
            Look::Said(said) => Some(Unsaid::Words(said)),
            Look::ToCome | Look::Failed(_) if self.acted => Some(Unsaid::Acted),
            Look::ToCome => Some(Unsaid::Failed(None)),
            Look::Failed(why) => Some(Unsaid::Failed(why)),
            Look::Fine => (self.acted || self.stuck.tried).then_some(Unsaid::Acted),
        }
    }
}

/// Which looks a side's turn is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looks<'a> {
    /// The one at this turn.
    At(&'a StuckTurn),
    /// Those that go on with this.
    On(GoesOn),
}

impl SideState {
    /// Has a look at `stuck` to come, unless it has one at that turn already.
    pub fn watch(&mut self, stuck: &Stuck) {
        if !self.watches.iter().any(|watch| watch.stuck.turn == stuck.turn) {
            self.watches.push(Watch {
                stuck: stuck.clone(),
                look: Look::ToCome,
                acted: false,
                asked: Vec::new(),
                goes_on: None,
            });
        }
    }

    /// Nothing is left to look at in `turn`.
    pub fn unwatch(&mut self, turn: &StuckTurn) {
        self.watches.retain(|watch| watch.stuck.turn != *turn);
    }

    /// The looks its running turn is about.
    fn looks(&mut self, which: Looks<'_>) -> impl Iterator<Item = &mut Watch> {
        self.watches.iter_mut().filter(move |watch| match which {
            Looks::At(turn) => watch.stuck.turn == *turn,
            Looks::On(what) => watch.goes_on == Some(what),
        })
    }

    /// Its running turn did something about what it looks at.
    pub fn acted(&mut self, which: Looks<'_>) {
        for watch in self.looks(which) {
            watch.acted = true;
        }
    }

    /// Its running turn came to `look`. A later one that fails, or says nothing, leaves what an earlier one said.
    pub fn looked(&mut self, which: Looks<'_>, look: &Look) {
        if matches!(which, Looks::On(_)) && matches!(look, Look::Failed(_)) {
            return;
        }
        for watch in self.looks(which) {
            watch.look = look.clone();
        }
    }

    /// The looks its running turn is about have it ask `question`.
    pub fn looks_ask(&mut self, question: &str) {
        self.on_looks(|side, which| side.looks(which).for_each(|watch| watch.asked.push(question.to_owned())));
    }

    /// Lets `edit` change it with the looks its running turn is about. None when that is about none.
    pub fn on_looks<T>(&mut self, edit: impl FnOnce(&mut Self, Looks<'_>) -> T) -> Option<T> {
        let running = self.turn.clone().filter(|running| running.question.is_none())?;
        Some(edit(self, running.why.looks()?))
    }

    /// Its turn that begins reads the answers to `questions`: what asked them goes on.
    pub fn looks_go_on(&mut self, questions: &[String]) {
        for watch in &mut self.watches {
            if watch.asked.iter().any(|asked| questions.contains(asked)) {
                watch.goes_on = Some(GoesOn::Answers);
            }
        }
    }

    /// A turn of it about `which`, if any, ended. `left`: its agent runs something in the background still. `went`: the
    /// turn didn't fail, so it told of what an earlier one had left running.
    pub fn looks_rest(&mut self, which: Option<Looks<'_>>, left: bool, went: bool) {
        if let Some(which) = which {
            self.looks(which).for_each(|watch| watch.goes_on = left.then_some(GoesOn::Background));
        }
        if !left && went {
            self.looks(Looks::On(GoesOn::Background)).for_each(|watch| watch.goes_on = None);
        }
    }

    /// Takes the looks that nothing more comes of: they had their turns, and no question they asked is still
    /// open, as `is_open` says of a look at that turn.
    pub fn looks_over(&mut self, is_open: impl Fn(&Stuck, &String) -> bool) -> Vec<Watch> {
        let over = |watch: &mut Watch| {
            let waits = watch.asked.iter().any(|asked| is_open(&watch.stuck, asked));
            watch.look != Look::ToCome && watch.goes_on.is_none() && !waits
        };
        self.watches.extract_if(.., over).collect()
    }

    /// Its running turn handed its home something: that is what it hears of what the turn looks at. Whether that was
    /// anything.
    pub fn told_of_looks(&mut self, which: Looks<'_>) -> bool {
        let told: Vec<StuckTurn> = self.looks(which).map(|watch| watch.stuck.turn.clone()).collect();
        for turn in &told {
            self.unwatch(turn);
        }
        !told.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stuck(tried: bool) -> Stuck {
        Stuck {
            turn: StuckTurn::Work { task: "i1".into(), thread: "t1".into() },
            name: "Build".into(),
            evidence: "it loops".into(),
            level: Access::Allow,
            hops: 1,
            tried,
        }
    }

    fn said(text: &str) -> Said {
        Said::of(text.into(), Access::Allow, 1).expect("words")
    }

    /// What its home hears where the turn about it came to `looks`, and `acted`.
    fn hears(tried: bool, acted: bool, looks: &[Look]) -> Option<Unsaid> {
        let (stuck, mut side) = (stuck(tried), SideState::default());
        side.watch(&stuck);
        side.watch(&stuck);
        assert_eq!(side.watches.len(), 1, "one look at a turn at a time");
        for (n, look) in looks.iter().enumerate() {
            let which = if n == 0 { Looks::At(&stuck.turn) } else { Looks::On(GoesOn::Background) };
            if acted {
                side.acted(which);
            }
            side.looked(which, look);
            side.looks_rest(Some(which), n + 1 < looks.len(), true);
        }
        side.watches.pop().expect("its look").unsaid()
    }

    #[test]
    fn only_a_look_that_finds_nothing_wrong_goes_unsaid() {
        assert_eq!(hears(false, false, &[Look::Fine]), None);
        assert_eq!(hears(false, true, &[Look::Fine]), Some(Unsaid::Acted));
        assert_eq!(hears(true, false, &[Look::Fine]), Some(Unsaid::Acted), "it was tried before");
        assert_eq!(hears(false, false, &[]), Some(Unsaid::Failed(None)), "nobody looked");
        assert_eq!(hears(false, true, &[Look::Failed(None)]), Some(Unsaid::Acted));
        let failed = Look::Failed(Some("no agent".into()));
        assert_eq!(hears(false, false, &[failed]), Some(Unsaid::Failed(Some("no agent".into()))));
        let words = Look::Said(said("which one?"));
        assert_eq!(hears(false, false, std::slice::from_ref(&words)), Some(Unsaid::Words(said("which one?"))));
        // What it asked came back, and the turn on that has the last word unless it fails.
        assert_eq!(hears(false, false, &[words.clone(), Look::Fine]), None);
        assert_eq!(hears(false, false, &[words, Look::Failed(None)]), Some(Unsaid::Words(said("which one?"))));
    }

    #[test]
    fn what_a_turn_hands_on_stands_for_the_looks_it_is_about() {
        let mut side = SideState::default();
        side.watch(&stuck(false));
        let answers = Looks::On(GoesOn::Answers);
        assert!(!side.told_of_looks(answers), "its turn is still to come");
        side.watches[0].asked.push("q".into());
        side.looked(Looks::At(&stuck(false).turn), &Look::Said(said("asked it")));
        side.looks_go_on(&["another".to_owned()]);
        assert!(!side.told_of_looks(answers), "that answer isn't its");
        side.looks_go_on(&["q".to_owned()]);
        assert!(side.told_of_looks(answers) && side.watches.is_empty());
    }
}
