//! The user's groups (docs/features/groups-and-replies.md#who-answers): who answers, whom a member asks there, and a
//! host that dies, or a Stop, while several answer.

use super::*;

/// Bots `names` and a group of them, in that order, with the user's `limits`.
async fn crew(host: &Host, names: &[&str], limits: Value) -> (String, Vec<String>) {
    let mut members = Vec::new();
    for name in names {
        members.push(bot(host, name, "").await);
    }
    let group = host.call("createBot", json!({"name": "Crew", "kind": "group", "members": members})).await;
    let group = group["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("updateBot", json!({"id": group, "limits": limits})).await;
    (group, members)
}

/// Waits for the group's line that starts with `words`.
async fn notes(host: &Host, group: &str, words: &str) -> String {
    let mut said = None;
    common::eventually(words, FLOW, async || {
        let history = host.call("history", json!({"botId": group})).await;
        let notices = history["entries"].as_array().into_iter().flatten().filter(|e| e["kind"] == "notice");
        said =
            notices.filter_map(|e| e["data"]["text"].as_str()).find(|text| text.starts_with(words)).map(str::to_owned);
        said.is_some()
    })
    .await;
    said.expect("eventually returned only once it was said")
}

/// Nobody is tagged and whoever is asked doesn't know: it asks the member that does, whose answer shows in the group, and
/// then gives the user the answer, with nothing for the user to do meanwhile.
#[tokio::test]
async fn a_member_that_doesnt_know_asks_the_one_that_does() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo", "Cy"], json!({})).await;
    let [a, b, c] = &members[..] else { unreachable!("three members") };
    host.call("updateBot", json!({"id": c, "description": "Knows the servers"})).await;
    script(
        &host,
        b,
        &json!([
            {"when": "@Bo hello", "say": "Hi."},
            {"when": "which port is it?", "calls": [asks(c, "Which one does staging use?")], "say": "I asked Cy."},
            {"when": "8443, I looked.", "say": "Staging is on 8443."},
        ]),
    );
    script(&host, c, &json!([{"when": "Which one does staging use?", "say": "8443, I looked."}]));
    say(&host, &group, "@Bo hello").await;
    hears(&host, &group, "Hi.").await;
    all_settled(&host).await;
    say(&host, &group, "which port is it?").await;
    hears(&host, &group, "Staging is on 8443.").await;
    all_settled(&host).await;
    let said = ["Hi.", "I asked Cy.", "8443, I looked.", "Staging is on 8443."];
    let shown: Vec<String> = finals(&host, &group).await;
    assert_eq!(shown.iter().filter(|text| said.contains(&text.as_str())).count(), 4, "{shown:?}");
    assert!(prompts(&host, a).is_empty(), "nobody else is woken");
    let asked = prompts(&host, b).swap_remove(1);
    assert!(asked.contains("Knows the servers") && asked.contains("instead of guessing"), "{asked}");
}

/// One message to several: each answers in the group, without the other's answer, and the one that asked reads both in
/// one turn.
#[tokio::test]
async fn a_member_asks_two_in_one_message() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo", "Cy"], json!({})).await;
    let [a, b, c] = &members[..] else { unreachable!("three members") };
    let both = json!(["chat", "send_message", {"to": format!("bot:{b},bot:{c}"), "text": "Is your part ready?"}]);
    script(
        &host,
        a,
        &json!([
            {"when": "Can we ship?", "calls": [both], "say": "I asked both."},
            {"when": ["Bo is done.", "Cy is too."], "say": "Yes, both are ready."},
        ]),
    );
    script(&host, b, &json!([{"when": "Is your part ready?", "say": "Bo is done."}]));
    script(&host, c, &json!([{"when": "Is your part ready?", "say": "Cy is too."}]));
    say(&host, &group, "@Ada Can we ship?").await;
    hears(&host, &group, "Yes, both are ready.").await;
    all_settled(&host).await;
    assert_eq!([a, b, c].map(|member| prompts(&host, member).len()), [2, 1, 1]);
    let asked = finals(&host, &group).await.iter().filter(|text| *text == "Is your part ready?").count();
    assert_eq!(asked, 1, "one message, to both");
}

/// A bot puts words in its group from its own chat: they show there as its message, and nobody has a turn for them.
#[tokio::test]
async fn a_bot_posts_in_its_group_from_its_own_chat() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo"], json!({})).await;
    let post = json!(["chat", "send_message", {"to": format!("group:{group}"), "text": "The release is out."}]);
    script(&host, &members[0], &json!([{"when": "Tell the crew", "calls": [post], "say": "Told them."}]));
    say(&host, &members[0], "Tell the crew").await;
    hears(&host, &members[0], "Told them.").await;
    all_settled(&host).await;
    assert_eq!(finals(&host, &group).await, ["The release is out."]);
    assert_eq!(prompts(&host, &members[1]).len(), 0);
}

/// Members ask each other on and on until the user's limit; the answer to the user is the first round.
#[tokio::test]
async fn members_stop_asking_at_the_groups_round_limit() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo", "Cy"], json!({"groupRounds": {"on": true, "at": 2}})).await;
    let [a, b, c] = &members[..] else { unreachable!("three members") };
    script(&host, a, &json!([{"when": "Which day?", "calls": [asks(b, "Is Friday free?")], "say": "I asked Bo."}]));
    script(&host, b, &json!([{"when": "Is Friday free?", "calls": [asks(c, "Is it?")], "say": "It is."}]));
    say(&host, &group, "@Ada Which day?").await;
    let note = notes(&host, &group, "The room stopped").await;
    assert_eq!(note, "The room stopped after 2 rounds, its limit in the group's settings.");
    all_settled(&host).await;
    let refused = host.log(b, "calls.jsonl").swap_remove(0);
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(prompts(&host, c).is_empty(), "nobody was asked");
}

/// Of those the user tags, only as many answer as the group's limit on replies leaves, and the last one is among them.
#[tokio::test]
async fn those_tagged_stop_at_the_groups_reply_limit() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo", "Cy"], json!({"groupReplies": {"on": true, "at": 2}})).await;
    for (member, says) in members.iter().zip(["ada", "bo", "cy"]) {
        script(&host, member, &json!([{"when": "Which day?", "say": says}]));
    }
    say(&host, &group, "@Ada @Bo @Cy Which day?").await;
    let note = notes(&host, &group, "The room stopped").await;
    assert_eq!(note, "The room stopped after 2 replies, its limit in the group's settings.");
    all_settled(&host).await;
    assert_eq!(finals(&host, &group).await, ["ada", "cy"]);
}

/// Three are asked: Ada has answered, Bo is at it, Cy goes last. The group, and the three.
async fn midway(host: &Host) -> (String, Vec<String>) {
    let (group, members) = crew(host, &["Ada", "Bo", "Cy"], json!({})).await;
    let asked_again = json!({"when": "And now?", "say": "ada again"});
    script(host, &members[0], &json!([asked_again, {"when": "Which day?", "say": "ada"}]));
    let goes_on = json!({"when": "Codync restarted", "say": "bo"});
    script(host, &members[1], &json!([{"when": "Which day?", "hold": true, "say": "bo"}, goes_on]));
    script(host, &members[2], &json!([{"when": "Which day?", "say": "cy"}]));
    say(host, &group, "@all @Cy Which day?").await;
    hears(host, &group, "ada").await;
    // The host that dies here knows it: one that dies before it saved that Bo has the question makes Bo begin again.
    let knows = || open_rounds(host).iter().any(|round| round["sides"][&members[1]]["turn"].is_object());
    common::eventually("Bo is at it", FLOW, async || prompts(host, &members[1]).len() == 1 && knows()).await;
    assert!(prompts(host, &members[2]).is_empty(), "the last one waits for Bo");
    (group, members)
}

/// The host dies while one of three is at its answer: each still answers once, and the last one reads them all.
async fn each_answers_once_after(shims: &str, crash: bool) {
    let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new(shims))]).await;
    let (group, members) = midway(&host).await;
    if crash {
        host.crash();
    }
    host.restart(|_| {}).await;
    release(&host, &members[1]);
    hears(&host, &group, "cy").await;
    all_settled(&host).await;
    assert_eq!(finals(&host, &group).await, ["ada", "bo", "cy"]);
    let last = prompts(&host, &members[2]);
    let [last] = &last[..] else { panic!("one turn: {last:?}") };
    assert!(last.contains("You go last") && last.contains("ada") && last.contains("bo"), "{last}");
}

#[tokio::test]
async fn a_host_that_stops_midway_has_each_answer_once() {
    each_answers_once_after("off", false).await;
}

#[cfg(unix)] // Windows has no shim (docs/architecture/agent-shim.md): its agents always end with the host.
#[tokio::test]
async fn a_host_that_crashes_midway_while_its_agents_run_on_has_each_answer_once() {
    each_answers_once_after("on", true).await;
}

#[tokio::test]
async fn stop_ends_who_answers_and_who_was_to_go_last() {
    let host = Host::start().await;
    let (group, members) = midway(&host).await;
    host.call("stop", json!({"botId": group})).await;
    all_settled(&host).await;
    release(&host, &members[1]);
    say(&host, &group, "@Ada And now?").await;
    hears(&host, &group, "ada again").await;
    all_settled(&host).await;
    assert!(prompts(&host, &members[2]).is_empty(), "the last one never began");
    assert_eq!(finals(&host, &group).await, ["ada", "ada again"]);
}

/// Ada, still at her answer, asked Bo, who hasn't begun. The group, Ada and Bo.
async fn asked_while_at_it(host: &Host) -> (String, String, String) {
    let (group, members) = crew(host, &["Ada", "Bo"], json!({})).await;
    let [a, b] = <[String; 2]>::try_from(members).expect("two members");
    script(
        host,
        &a,
        &json!([
            {"when": "Friday is free.", "say": "Friday then."},
            {"when": "what about lunch?", "say": "Lunch at noon."},
            {"when": "Which day?", "calls": [asks(&b, "Is Friday free?")], "hold": true, "say": "I asked Bo."},
        ]),
    );
    script(host, &b, &json!([{"when": "Is Friday free?", "say": "Friday is free."}]));
    say(host, &group, "@Ada Which day?").await;
    common::eventually("Ada asked Bo", FLOW, async || !host.log(&a, "calls.jsonl").is_empty()).await;
    assert!(prompts(host, &b).is_empty(), "Bo waits for Ada to finish");
    (group, a, b)
}

/// The user writes to Ada again before Bo, whom she asked, has begun: Bo is asked all the same, once (#1645).
#[tokio::test]
async fn a_member_asked_for_another_is_still_asked_after_the_user_writes_again() {
    let host = Host::start().await;
    let (group, a, b) = asked_while_at_it(&host).await;
    say(&host, &group, "@Ada what about lunch?").await;
    release(&host, &a);
    hears(&host, &group, "Friday then.").await;
    all_settled(&host).await;
    let said = finals(&host, &group).await;
    for text in ["I asked Bo.", "Is Friday free?", "Lunch at noon.", "Friday is free.", "Friday then."] {
        assert_eq!(said.iter().filter(|line| *line == text).count(), 1, "{text}: {said:?}");
    }
    assert_eq!([&a, &b].map(|member| prompts(&host, member).len()), [3, 1]);
}

/// The user's Stop is what drops a question that waits.
#[tokio::test]
async fn stop_drops_whom_a_member_asked() {
    let host = Host::start().await;
    let (group, a, b) = asked_while_at_it(&host).await;
    host.call("stop", json!({"botId": group})).await;
    all_settled(&host).await;
    say(&host, &group, "@Ada what about lunch?").await;
    hears(&host, &group, "Lunch at noon.").await;
    all_settled(&host).await;
    assert_eq!([&a, &b].map(|member| prompts(&host, member).len()), [2, 0]);
}

/// Naming the group a member talks in, beside whom it asks there, says nothing new: asked while others answer the same
/// message it asks nobody, and to whoever asked it the words are its answer.
#[tokio::test]
async fn naming_the_group_it_talks_in_changes_nothing() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo"], json!({})).await;
    let [a, b] = &members[..] else { unreachable!("two members") };
    let there =
        |to: &str, text: &str| json!(["chat", "send_message", {"to": format!("group:{group},bot:{to}"), "text": text}]);
    script(
        &host,
        a,
        &json!([
            {"when": "Can we ship?", "calls": [there(b, "Is the build green?")], "say": "I think so."},
            {"when": "It is 8443.", "say": "So 8443."},
            {"when": "Which port?", "calls": [asks(b, "Do you know the port?")], "say": "I asked Bo."},
        ]),
    );
    script(
        &host,
        b,
        &json!([
            {"when": "Do you know the port?", "calls": [there(a, "It is 8443.")]},
            {"when": "Can we ship?", "say": "Yes, ship it."},
        ]),
    );
    say(&host, &group, "@Ada @Bo Can we ship?").await;
    hears(&host, &group, "Yes, ship it.").await;
    all_settled(&host).await;
    assert_eq!([a, b].map(|member| prompts(&host, member).len()), [1, 1], "Bo answers last anyway");
    say(&host, &group, "@Ada Which port?").await;
    hears(&host, &group, "So 8443.").await;
    all_settled(&host).await;
    assert_eq!([a, b].map(|member| prompts(&host, member).len()), [3, 2], "it was the answer, not a new question");
}

/// One of two can't be asked: the other has the message, and whoever asked hears which.
#[tokio::test]
async fn what_one_of_two_is_refused_the_other_still_has() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo"], json!({"groupRounds": {"on": true, "at": 1}})).await;
    let (a, b, d) = (&members[0], &members[1], bot(&host, "Dee", "").await);
    let both = json!(["chat", "send_message", {"to": format!("bot:{b},bot:{d}"), "text": "Is Friday free?"}]);
    script(&host, a, &json!([{"when": "Which day?", "calls": [both], "say": "I asked."}]));
    say(&host, &group, "@Ada Which day?").await;
    hears(&host, &group, "I asked.").await;
    all_settled(&host).await;
    let came = host.log(a, "calls.jsonl").swap_remove(0);
    assert_ne!(came["isError"], true, "{came}");
    let came = came.to_string();
    assert!(came.contains("refused") && came.contains("waiting"), "{came}");
    assert_eq!((prompts(&host, b).len(), prompts(&host, &d).len()), (0, 1));
}

/// The user put a bot they hide in a group: there it asks and is asked as the others are.
#[tokio::test]
async fn a_hidden_member_takes_part_in_its_group() {
    let host = Host::start().await;
    let (group, members) = crew(&host, &["Ada", "Bo", "Cy"], json!({})).await;
    let [a, b, c] = &members[..] else { unreachable!("three members") };
    host.call("updateBot", json!({"id": b, "hidden": true})).await;
    let outside = bot(&host, "Di", "").await;
    let asked = json!({"when": "Which day?", "calls": [asks(b, "Is Friday free?")], "say": "I asked Bo."});
    script(&host, a, &json!([{"when": "Friday it is.", "say": "Friday."}, asked]));
    let asked = json!({"when": "Is Friday free?", "calls": [asks(&outside, "And for you?"), asks(c, "Is it for you?")],
        "say": "I asked Cy."});
    script(&host, b, &json!([{"when": "For me it is.", "say": "Friday it is."}, asked]));
    script(&host, c, &json!([{"when": "Is it for you?", "say": "For me it is."}]));
    say(&host, &group, "@Ada Which day?").await;
    hears(&host, &group, "Friday.").await;
    all_settled(&host).await;
    let history = host.call("history", json!({"botId": outside})).await;
    assert_eq!(history["entries"], json!([]), "outside its group it reaches nobody");
}
