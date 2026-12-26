//! What a side is told of who answers the user's words with it ([`Panel`]): alone, at the same time as others, or last,
//! with the others' answers before it. Guidance, never a limit, and what the tests of it came to
//! (docs/design/agent-collaboration-research/our-own-test.md#the-guidance).

use crate::chat::group::PASS;
use crate::store::rounds::{Panel, Stands};

/// What the turn of `me` (its id) on the message of `panel` is for. `name`: what `me` calls a side.
pub(super) fn lead(panel: Option<&Panel>, me: &str, others_here: bool, name: impl Fn(&str) -> String) -> String {
    match panel {
        Some(panel) if panel.is_apart(me) => first(panel, me, &name),
        Some(panel) if panel.last.as_deref() == Some(me) => last(panel, me, &name),
        _ => alone(panel.is_some_and(|panel| !panel.then.is_empty()), others_here),
    }
}

/// It is the only one asked. `next`: somebody takes the message when it passes.
// interface-text-ok: the agent reads it
fn alone(next: bool, others_here: bool) -> String {
    if !others_here {
        return format!(
            "The user wrote here. Answer if you have something worth adding, or reply exactly \"{PASS}\" if you don't."
        );
    }
    // Thanks went from one to the next, since each passed them on: they woke the whole group.
    let pass = if next { ", since the next participant is then woken for it" } else { "" };
    format!(
        "The user wrote here, and you alone are asked. Answer them. What you don't know and another participant should, \
         ask that one for with send_message instead of guessing: its answer shows here, and you then give the user your \
         conclusion. Thanks or small talk ends with you: a reaction is enough, or a short word. Reply exactly \
         \"{PASS}\" only when they need an answer you can't help with at all{pass}."
    )
}

/// It answers at the same time as others, before the one that goes last.
// interface-text-ok: the agent reads it
fn first(panel: &Panel, me: &str, name: &impl Fn(&str) -> String) -> String {
    let last = panel.last.as_deref().map(name).unwrap_or_default();
    let all: Vec<String> = panel.seats.iter().map(|seat| name(&seat.side)).collect();
    let beside: Vec<String> =
        panel.others(me).filter(|seat| panel.last.as_ref() != Some(&seat.side)).map(|seat| name(&seat.side)).collect();
    let how = match beside.as_slice() {
        [] => format!("You answer first; {last} goes last and reads your answer."),
        [one] => format!(
            "You and {one} answer at the same time and don't see each other's answer; {last} goes last and reads both."
        ),
        more => format!(
            "You, {} answer at the same time and don't see each other's answers; {last} goes last and reads all of them.",
            listed(more)
        ),
    };
    let asked = if all.len() == 2 { "both" } else { "all" };
    format!(
        "({} are {asked} asked this. {how} Start with what you know or have checked that the others may not: your \
         memory, your folder, your tools. Name one thing that speaks against your view. If a fact is missing that \
         another member should have, say which one and who, instead of guessing. This is a view, not work: change no \
         files.)",
        listed(&all)
    )
}

/// It goes last, and reads what the others said.
// interface-text-ok: the agent reads it
fn last(panel: &Panel, me: &str, name: &impl Fn(&str) -> String) -> String {
    let who = |of: &[Stands]| -> Vec<String> {
        panel.others(me).filter(|seat| of.contains(&seat.stands)).map(|seat| name(&seat.side)).collect()
    };
    let answered = who(&[Stands::Answered]);
    let mut how = match answered.as_slice() {
        [] => "The others were asked the same before you.".to_owned(),
        [one] => format!("{one} was asked the same and answered first; its answer is below."),
        more => format!(
            "{} were asked the same and answered at the same time, without seeing each other's answer; theirs are below.",
            listed(more)
        ),
    };
    for (of, what) in [
        (Stands::Passed, "had nothing to add"),
        (Stands::Failed, "couldn't answer"),
        (Stands::LeftOut, "got no turn: the user limits the replies here"),
        (Stands::Waits, "is still at work and answers later"),
    ] {
        for one in who(&[of]) {
            how.extend([" ", &one, " ", what, "."]);
        }
    }
    format!(
        "({how} You go last, and the user decides by your message. Start with what you know or have checked that they \
         may not, give your own view, say where they agree, where they differ, and which way you would go. Check what \
         you can yourself before you build on it; where two claims clash, go by the one that was checked or is newer. \
         Give that answer now, with a line on what is still open. Only if you can't choose at all without a fact that \
         another member can look up, ask that member for just that with send_message instead of guessing: you then \
         answer the user once you have it. A message starts that member's turn, so send none otherwise.)"
    )
}

/// `names` as a sentence lists them.
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::rounds::Picked;

    fn panel(sides: &[&str]) -> Panel {
        let sides: Vec<String> = sides.iter().map(|side| (*side).to_owned()).collect();
        Panel::new("m".into(), 1, Picked::Named, &sides, Vec::new())
    }

    fn said(panel: &Panel, me: &str) -> String {
        lead(Some(panel), me, true, str::to_uppercase)
    }

    #[test]
    fn each_hears_who_answers_with_it_and_who_goes_last() {
        let three = panel(&["ada", "ben", "cleo"]);
        assert!(said(&three, "ada").starts_with(
            "(ADA, BEN and CLEO are all asked this. You and BEN answer at the same time and don't see each other's \
             answer; CLEO goes last and reads both. Start with what you know"
        ));
        let two = panel(&["ada", "ben"]);
        assert!(said(&two, "ada").starts_with(
            "(ADA and BEN are both asked this. You answer first; BEN goes last and reads your answer. Start with"
        ));
        assert!(said(&panel(&["a", "b", "c", "d"]), "a").contains("You, B and C answer at the same time"));
        assert!(said(&panel(&["ada"]), "ada").starts_with("The user wrote here, and you alone are asked."));
        assert!(said(&panel(&["ada"]), "ada").contains("Thanks or small talk ends with you: a reaction is enough"));
    }

    #[test]
    fn the_last_one_hears_who_answered_and_who_didnt() {
        let mut four = panel(&["ada", "ben", "dan", "cleo"]);
        four.seats[0].stands = Stands::Answered;
        four.seats[1].stands = Stands::Answered;
        four.seats[2].stands = Stands::Failed;
        assert!(said(&four, "cleo").starts_with(
            "(ADA and BEN were asked the same and answered at the same time, without seeing each other's answer; \
             theirs are below. DAN couldn't answer. You go last, and the user decides by your message."
        ));
        four.seats[1].stands = Stands::Waits;
        assert!(said(&four, "cleo").contains(
            "(ADA was asked the same and answered first; its answer is below. DAN couldn't answer. BEN is still at work"
        ));
    }
}
