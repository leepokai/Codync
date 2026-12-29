//! What comes back to one side of a page of three, its report or its follow-up: whose turn that is, and that it is lost
//! by no turn it waits behind, no Stop, no restart and no change of who is there.

use super::several::{KINDS, Kind, talk};
use super::*;

/// Bo's build came back while Ada answers the user, and Bo's look at it is due too.
fn waits_behind_ada(talk: &Talk) -> GroupTurn {
    let page = &talk.page;
    user_says(&talk.hub, &setup(&talk.hub, page), &json!({"text": "@Ada Friday?"}), None).unwrap();
    let (side, turn) = talk.begins(page);
    assert_eq!(side, "a");
    talk.has_session(page, "a");
    talk.works("b", "task", None, Some(Ok("It builds.")));
    talk.reports("b", page, "task");
    talk.hub.routines.due_for_test(&talk.hub, "b", Some(page), "Check the shop");
    turn
}

/// How many follow-ups of Bo's wait.
fn bos_follow_ups(talk: &Talk) -> usize {
    talk.hub.routines.list("b")["followUps"].as_array().map_or(0, Vec::len)
}

#[tokio::test]
async fn what_comes_back_to_a_side_wakes_that_side_alone_once_its_turn_comes() {
    for kind in KINDS {
        let talk = talk(kind);
        let turn = waits_behind_ada(&talk);
        assert_eq!(bos_follow_ups(&talk), 1, "{kind:?}: it is on the list until its turn begins");
        talk.ends("a", &turn, Ok(Some("Friday.")), false);
        let (who, prompt) = talk.runs(&talk.page, Ok(Some("The build is through.")));
        assert!(who == "b" && prompt.contains("It builds."), "{kind:?}: {who}: {prompt}");
        let (who, prompt) = talk.runs(&talk.page, Ok(None));
        assert!(who == "b" && prompt.contains("Check the shop"), "{kind:?}: {who}: {prompt}");
        assert_eq!(bos_follow_ups(&talk), 0);
        assert!(talk.due(&talk.page).is_empty() && talk.settles(&talk.page), "{kind:?}: it wakes nobody else");
        // Bo works for the group there; on a page the bots share, his own chat hears of his work too.
        let home: &[&str] = match kind {
            Kind::Group => &[],
            Kind::Shared => &["b: It builds."],
        };
        assert_eq!(talk.homes_hear(), home, "{kind:?}");
    }
}

#[tokio::test]
async fn what_waits_for_a_side_outlasts_the_host() {
    for kind in KINDS {
        let talk = talk(kind);
        waits_behind_ada(&talk);
        talk.restarts();
        talk.hands_out_again("b", &talk.page);
        talk.hub.routines.send_due_follow_ups(&talk.hub, crate::store::now_ms() + 120_000).unwrap();
        let (who, _) = talk.runs(&talk.page, Ok(Some("Friday.")));
        assert_eq!(who, "a", "{kind:?}: the turn that was cut off");
        let mut read = Vec::new();
        while !talk.due(&talk.page).is_empty() {
            let (who, prompt) = talk.runs(&talk.page, Ok(None));
            assert_eq!(who, "b", "{kind:?}");
            read.extend(["It builds.", "Check the shop"].into_iter().filter(|words| prompt.contains(words)));
        }
        assert_eq!(read, ["It builds.", "Check the shop"], "{kind:?}: each once");
    }
}

/// The report a stop takes the turn from isn't lost: Bo's own chat gets it. Its follow-up is off.
#[tokio::test]
async fn a_stop_sends_a_report_that_waits_home() {
    for kind in KINDS {
        let talk = talk(kind);
        let turn = waits_behind_ada(&talk);
        stop(&talk.hub, &talk.page);
        talk.ends("a", &turn, Err("stopped"), false);
        assert!(talk.due(&talk.page).is_empty() && talk.settles(&talk.page), "{kind:?}");
        assert_eq!(bos_follow_ups(&talk), 0, "{kind:?}");
        let heard = talk.homes_hear();
        assert!(
            heard.len() == 1 && heard[0].starts_with("b: ") && heard[0].contains("It builds."),
            "{kind:?}: {heard:?}"
        );
    }
}

/// Whoever left while something of its waited has no turn there: its report goes to its own chat.
#[tokio::test]
async fn a_report_of_a_side_that_left_goes_home() {
    for kind in KINDS {
        let talk = talk(kind);
        let turn = waits_behind_ada(&talk);
        let came = work::report_of(&talk.hub.store, "b", "task").expect("a report");
        let mut page = setup(&talk.hub, &talk.page);
        page.members.retain(|member| member != "b");
        talk.hub.store.save_bot(&page).unwrap();
        talk.ends("a", &turn, Ok(Some("Friday.")), false);
        while let Some((token, due)) = talk.next(&talk.page) {
            assert_eq!(due.side, "b");
            turn::take(talk.hub.clone(), talk.page.clone(), token, due).await;
        }
        assert!(talk.settles(&talk.page), "{kind:?}");
        assert_eq!(bos_follow_ups(&talk), 0, "{kind:?}");
        let heard = talk.homes_hear();
        assert!(
            heard.len() == 1 && heard[0].starts_with("b: ") && heard[0].contains("It builds."),
            "{kind:?}: {heard:?}"
        );
        assert!(!report(&talk.hub, "b", &talk.page, &came), "{kind:?}: nor does a later one come here");
    }
}
