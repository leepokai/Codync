use super::*;

#[tokio::test]
async fn generated_files_are_selectable_cards_without_duplicate_fallback_text() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut app = App::new(crate::tui::net::Client::new("http://127.0.0.1:1", Some("fixture")), tx, String::new());
    app.on_msg(Msg::Event(json!({"type":"bot", "bot":{"id":"bot", "name":"Files", "cwd":"/workspace", "backend":"custom", "status":"idle"}})));
    app.on_msg(Msg::Event(json!({"type":"entry", "entry":{"id":"file-entry", "botId":"bot", "seq":1, "kind":"agent", "turn":1, "data":{"author":"bot", "text":"fallback must stay hidden", "final":true, "files":[{"id":"file", "name":".empty", "size":0, "sha256":"hash"}]}}})));
    let bot = app.bots.get("bot").unwrap();
    let chat = build_chat(&app, bot, 80);
    let text = chat.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
    assert!(text.contains(".empty"));
    assert!(text.contains("f to download"));
    assert!(!text.contains("fallback must stay hidden"));
    assert!(chat.messages.iter().any(|(id, _, _)| id == "file-entry"));
}

#[tokio::test]
async fn a_voice_note_shows_its_message_under_its_file_line() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let mut app = app_with_bots();
    app.on_msg(Msg::Event(
        json!({"type":"entry", "entry":{"id":"spoken", "botId":"a", "seq":1, "kind":"agent", "turn":1,
        "data":{"author":"a", "text":"Here is the plan.", "final":true, "voiceNote":true,
                "files":[{"id":"file", "name":"note.m4a", "size":2048, "sha256":"hash"}]}}}),
    ));
    let chat = build_chat(&app, &app.bots["a"], 80);
    let lines: Vec<_> = chat.lines.iter().map(ToString::to_string).collect();
    let file = lines.iter().position(|l| l.contains("note.m4a")).unwrap();
    let message = lines.iter().position(|l| l.contains("Here is the plan.")).unwrap();
    assert!(file < message, "{lines:?}");
    assert!(chat.texts.iter().any(|&(from, to)| (from..to).contains(&message)), "find searches the note's text");
}

#[tokio::test]
async fn an_artifact_card_is_one_line_with_its_newest_title() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let mut app = app_with_bots();
    app.on_msg(Msg::Event(
        json!({"type":"entry", "entry":{"id":"card", "botId":"a", "seq":1, "kind":"agent", "turn":1,
        "data":{"author":"a", "text":"Artifact: Weekly report", "final":true,
                "artifact":{"id":"p", "title":"Weekly report", "updatedAt":1}}}}),
    ));
    let text = |app: &App| {
        let chat = build_chat(app, &app.bots["a"], 80);
        assert!(chat.messages.iter().any(|(id, _, _)| id == "card"), "a card can be picked");
        chat.lines.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let lines = text(&app);
    assert!(lines.iter().any(|l| l == " ▤ Artifact: Weekly report"), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("o opens it in the browser · f saves it")));
    app.on_msg(Msg::Event(json!({"type":"artifact", "artifact":{"id":"p", "botId":"a", "title":"Q4 report", "size":1,
        "sha256":"0".repeat(64), "createdAt":0, "updatedAt":2}})));
    let lines = text(&app);
    assert!(lines.iter().any(|l| l == " ▤ Artifact: Q4 report"), "a rename shows: {lines:?}");
    assert!(!lines.iter().any(|l| l.contains("Weekly report")));
}

#[tokio::test]
async fn what_a_thread_shares_in_the_chat_says_it_comes_from_the_background() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let mut app = app_with_bots();
    let thread = json!({"id": "thread-1", "title": "Fix login"});
    let shared = [
        ("file", json!({"files": [{"id": "f", "name": "report.pdf", "size": 2048, "sha256": "hash"}]})),
        (
            "voice",
            json!({"voiceNote": true, "files": [{"id": "v", "name": "note.m4a", "size": 2048, "sha256": "hash"}]}),
        ),
        ("card", json!({"artifact": {"id": "p", "title": "Weekly report", "updatedAt": 1}})),
    ];
    for (seq, (id, more)) in (1..).zip(&shared) {
        // Each once from a thread and once from the chat itself.
        for (from_thread, id) in [(true, format!("thread-{id}")), (false, format!("own-{id}"))] {
            let mut data = json!({"author": "a", "text": "Said aloud.", "final": true});
            data.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
            if from_thread {
                data["thread"] = thread.clone();
                data["task"] = "i".into();
            }
            let seq = seq * 2 + i64::from(from_thread);
            app.on_msg(Msg::Event(
                json!({"type": "entry", "entry": {"id": id, "botId": "a", "seq": seq, "kind": "agent",
                "turn": seq, "data": data}}),
            ));
        }
    }
    let chat = build_chat(&app, &app.bots["a"], 80);
    let lines: Vec<_> = chat.lines.iter().map(ToString::to_string).collect();
    let from: Vec<usize> = (0..lines.len()).filter(|i| lines[*i] == " Work · Fix login").collect();
    assert_eq!(from.len(), 3, "the thread's three, none of the chat's own: {lines:?}");
    let under = |at: usize, text: &str| lines[at + 1].contains(text);
    assert!(
        lines.iter().filter(|l| l.contains("report.pdf")).count() == 2
            && from.iter().any(|at| under(*at, "report.pdf"))
    );
    assert!(from.iter().any(|at| under(*at, "note.m4a")), "a voice note");
    assert!(from.iter().any(|at| under(*at, "Artifact: Weekly report")), "an artifact card");
    assert!(lines[from[0] - 1].contains("Egan"), "under the bot's name: {lines:?}");
}

fn app_with_bots() -> App {
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    let mut app = App::new(super::super::super::net::Client::new("http://127.0.0.1:1", None), tx, String::new());
    for (id, name) in [("a", "Egan"), ("b", "Owen")] {
        app.on_msg(super::super::super::app::Msg::Event(serde_json::json!({"type":"bot","bot":{"id":id,"name":name}})));
    }
    app
}

fn link_entry(status: &str) -> Entry {
    Entry {
        id: "n".into(),
        seq: 1,
        turn: 1,
        kind: Kind::Notice,
        created_at: 0,
        data: serde_json::json!({
            "text": "Review feat/login\nand the tests", "style": "info",
            "conversation": {"id": "c", "name": "Owen", "status": status},
        }),
    }
}

#[test]
fn a_request_between_bots_links_to_their_conversation_and_says_how_it_stands() {
    let mut app = app_with_bots();
    let render = |app: &App, status: &str| {
        let mut out = Built::default();
        conversation_line(&mut out, app, "a", "a", &[&link_entry(status)], 80);
        out
    };
    let line = |out: &Built| out.lines[0].to_string().trim_end().to_owned();
    let open = render(&app, "sent");
    assert_eq!(open.lines.len(), 1, "who, never what");
    assert_eq!(line(&open), " · Messaged Owen · Working ›");
    assert!(matches!(open.buttons.as_slice(), [(_, 3, _, Click::Conversation(to))] if to.conversation == "c"));
    assert_eq!(open.messages.len(), 1);
    assert_eq!(line(&render(&app, "completed")), " · Messaged Owen ›");
    let failed = render(&app, "failed");
    assert_eq!(line(&failed), " × Messaged Owen · Failed ›");
    assert_eq!(failed.lines[0].spans[0].style, theme().red);

    let mut asked = link_entry("completed");
    asked.data["conversation"]["incoming"] = true.into();
    let mut out = Built::default();
    conversation_line(&mut out, &app, "a", "a", &[&asked], 80);
    assert_eq!(line(&out), " · From Owen ›");
    let first = link_entry("completed");
    let mut run = Built::default();
    conversation_line(&mut run, &app, "a", "a", &[&first, &asked], 80);
    assert_eq!(line(&run), " · 2 messages with Owen ›");

    // The conversation itself: not in the roster, a card waiting in it shows on the line.
    app.on_msg(super::super::super::app::Msg::Event(serde_json::json!({"type": "bot", "bot": {"id": "c",
        "name": "Egan ⇄ Reviewer", "kind": "group", "members": ["a"], "waiting": 1,
        "conversation": {"level": "ask", "peer": {"id": "reviewer@desk", "name": "Reviewer on desk"}}}})));
    assert_eq!(line(&render(&app, "sent")), " ◆ Messaged Owen · Waiting for you  Ask ›");
    assert!(app.roster().iter().all(|b| b.id != "c"), "a conversation isn't listed");
    assert_eq!(app.author_name(Some("reviewer@desk")), "Reviewer on desk");

    app.show_chat("a", None);
    app.open_conversation("c");
    assert_eq!(app.selected.as_deref(), Some("c"));
    assert!(app.leave_conversation());
    assert_eq!(app.selected.as_deref(), Some("a"));
}

#[test]
fn a_capsule_says_what_was_asked_handed_out_and_settled_on() {
    let app = app_with_bots();
    let link = |more: serde_json::Value| {
        let mut row = link_entry("completed");
        let to = row.data["conversation"].as_object_mut().expect("a link");
        to.extend(more.as_object().expect("fields").clone());
        row
    };
    let draw = |run: &[&Entry], width: usize| -> Vec<String> {
        let mut out = Built::default();
        conversation_line(&mut out, &app, "a", "a", run, width);
        assert_eq!(out.messages.len(), 1, "it can be picked");
        out.lines.iter().map(|l| l.to_string().trim_end().to_owned()).collect()
    };
    let name = "Fix login";
    let asked = link(serde_json::json!({"name": name, "lead": "asked", "incoming": true, "status": "sent",
        "app": {"label": "Cursor"}}));
    assert_eq!(draw(&[&asked], 80), [" · Asked by Fix login · Cursor · Working ›"]);
    let narrow = draw(&[&asked], 38);
    assert!(narrow[0].ends_with(" · Cursor · Working ›") && w(&narrow[0]) <= 38, "the name gives way: {narrow:?}");
    let mine = link(serde_json::json!({"name": "Egan", "lead": "asked", "incoming": false}));
    assert_eq!(draw(&[&mine], 80), [" · Asked Egan · Answered ›"]);

    // Handed out work stands as its task does, whatever came of a question on the way.
    let handed = link(serde_json::json!({"name": name, "lead": "handedOut", "incoming": false}));
    let lost = link(serde_json::json!({"name": name, "lead": "asked", "incoming": true, "status": "failed"}));
    assert_eq!(draw(&[&handed, &lost], 80), [" · Handed out Fix login ›"]);
    let mut settled = link_entry("completed");
    settled.data = serde_json::json!({"text": "Settled with Fix login: Done.",
        "conclusion": {"conversation": "c", "from": name, "text": "Done.", "level": "ask"}});
    assert_eq!(
        draw(&[&handed, &settled], 80),
        [" · Handed out Fix login · Settled  Ask ›", "   Done.", "   From Fix login, at Ask"]
    );
    assert_eq!(draw(&[&settled], 80), [" · From Fix login · Settled  Ask ›", "   Done.", "   From Fix login, at Ask"]);
    settled.data["conclusion"]["conversation"] = "".into();
    assert_eq!(draw(&[&settled], 80)[0], " · From Fix login · Settled  Ask", "it leads nowhere");
}

#[test]
fn a_capsule_in_a_thread_shows_the_mark_of_the_side_it_names() {
    use serde_json::json;
    let mut app = app_with_bots();
    // In thread `t` of Egan, `a`: how each conversation leads to it, and whose mark the capsule has.
    let mut mark = |members: serde_json::Value, peer: serde_json::Value, link: &serde_json::Value| {
        app.on_msg(super::super::super::app::Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "A talk",
            "kind": "group", "members": members, "conversation": {"peer": peer}}})));
        other_side(&app.bots["c"], &[link], "t", "a").map(str::to_owned)
    };
    let (asked, answer, messaged) =
        (json!({"lead": "asked", "incoming": false}), json!({"incoming": true}), json!({"incoming": false}));
    let none = serde_json::Value::Null;
    let mark_of = |id: &str| Some(id.to_owned());
    assert_eq!(mark(json!(["a", "t"]), none.clone(), &asked), mark_of("a"), "its own bot's chat");
    assert_eq!(mark(json!(["t", "u"]), none.clone(), &answer), mark_of("u"), "another thread");
    assert_eq!(mark(json!(["b", "t"]), none.clone(), &messaged), mark_of("b"), "another bot");
    // Not a side itself: the conversation its task came from, where its own bot answers.
    assert_eq!(mark(json!(["b", "a"]), none.clone(), &asked), mark_of("a"));
    assert_eq!(mark(json!(["b", "a"]), none.clone(), &answer), mark_of("a"));
    assert_eq!(mark(json!(["a", "b"]), none, &messaged), mark_of("b"), "what its bot wrote for it");
    let app_side = json!({"id": "app:cursor", "name": "Cursor"});
    assert_eq!(mark(json!(["b"]), app_side, &answer), mark_of("b"), "an outside app's thread");
    let away = json!({"id": "b2@desk", "name": "Owen on desk"});
    assert_eq!(mark(json!(["a"]), away, &answer), None, "a bot on another computer has no mark here");
}

#[test]
fn a_conversation_names_the_thread_that_asked_and_opens_it() {
    let app = app_with_bots();
    let mut talk = app.bots["a"].clone();
    talk.group = true;
    let render = |from: serde_json::Value| {
        let mut asked = link_entry("completed");
        asked.kind = Kind::Agent;
        asked.data = serde_json::json!({"text": "Is it safe?", "final": true, "author": "a", "fromThread": from});
        let mut out = Built::default();
        entry_lines(&mut out, &app, &talk, &asked, &HashMap::new(), 80);
        (out.lines[0].to_string(), out.buttons)
    };
    let (line, buttons) = render(serde_json::json!({"taskId": "t1", "title": "Fix login", "botId": "a"}));
    assert!(line.starts_with(" Egan ") && line.ends_with(" ↪ From thread Fix login ›"), "{line}");
    let [(0, x, wide, Click::ThreadAsk { bot, task })] = buttons.as_slice() else { panic!("no way to the thread") };
    assert_eq!((bot.as_str(), task.as_str(), usize::from(x + wide)), ("a", "t1", w(&line)));
    let cursor = serde_json::json!({"label": "Cursor"});
    let (line, _) = render(serde_json::json!({"taskId": "t1", "title": "Notes", "botId": "a", "app": cursor}));
    assert!(line.ends_with(" ↪ From Cursor's thread Notes ›"), "{line}");
    let hidden = serde_json::json!({"taskId": "t1", "title": "Notes", "botId": "a", "titleHidden": true});
    let (line, buttons) = render(hidden);
    assert!(line.ends_with(" ↪ From another thread") && buttons.is_empty(), "{line}");
    assert!(!render(serde_json::Value::Null).0.contains('↪'), "the chat's own question says nothing");
    // A thread that is a side of the conversation writes as itself: its bot's name, never a deleted bot's.
    let mut said = link_entry("completed");
    said.kind = Kind::Agent;
    said.data = serde_json::json!({"text": "Yes.", "final": true, "author": "thread-1",
        "fromThread": {"taskId": "t1", "title": "Fix login", "botId": "a"}});
    let mut out = Built::default();
    entry_lines(&mut out, &app, &talk, &said, &HashMap::new(), 80);
    assert!(out.lines[0].to_string().starts_with(" Egan "), "{}", out.lines[0]);
}

#[test]
fn memory_lines_and_kept_handoffs_stay_out_of_the_chat() {
    let app = app_with_bots();
    let mut line = link_entry("completed");
    line.data =
        serde_json::json!({"text": "Remembered: likes tea", "memory": {"action": "remember", "status": "done"}});
    let mut out = Built::default();
    entry_lines(&mut out, &app, &app.bots["a"], &line, &HashMap::new(), 80);
    assert!(out.lines.is_empty() && out.messages.is_empty());
    line.data = serde_json::json!({"text": "Kept this conversation.", "handoff": {"status": "kept"}});
    entry_lines(&mut out, &app, &app.bots["a"], &line, &HashMap::new(), 80);
    assert!(out.lines.is_empty(), "a kept handoff changed nothing");
    line.data =
        serde_json::json!({"text": "Earlier context was summarized to make room.", "compaction": {"byHost": true}});
    entry_lines(&mut out, &app, &app.bots["a"], &line, &HashMap::new(), 80);
    assert!(out.lines.is_empty(), "a summary keeps the same conversation going");
}

#[test]
fn a_routines_runs_in_a_row_are_one_counted_line() {
    use serde_json::json;
    let mut app = app_with_bots();
    let run = |routine: &str, name: &str| {
        ("notice", json!({"text": format!("Routine · {name}"), "routineId": routine, "runId": "r"}))
    };
    let mut chat = vec![run("a", "Scout"); 12];
    chat.push(run("a", "Scout triage"));
    chat.push(("notice", json!({"text": "Created memory", "memory": {}})));
    chat.push(run("a", "Scout triage"));
    chat.push(run("b", "Digest"));
    chat.push(run("a", "Scout"));
    chat.push(run("a", "Scout"));
    let failure = "Routine could not finish: no. Trying again in 1 minute.";
    chat.push(("notice", json!({"text": failure, "routineId": "a", "runId": "r", "retry": false})));
    chat.push(run("a", "Scout"));
    chat.push(("notice", json!({"text": "Updated routine: Scout", "routineId": "a"})));
    // An older host's failure notice has no retry key.
    let old = json!({"text": "Routine could not finish: old", "routineId": "a", "runId": "r", "style": "error"});
    chat.push(("notice", old));
    chat.push(run("a", "Scout"));
    for (i, (kind, data)) in chat.iter().enumerate() {
        let seq = i + 1;
        app.on_msg(crate::tui::app::Msg::Event(json!({"type": "entry", "entry": {
            "id": format!("n{seq}"), "botId": "a", "seq": seq, "kind": kind, "turn": 1, "createdAt": seq, "data": data}})));
    }
    // Runs an hour and then hours after the one before them still join its line.
    for (seq, at) in [(98, 3_600_500), (99, 8_000_000)] {
        app.on_msg(crate::tui::app::Msg::Event(json!({"type": "entry", "entry": {"id": format!("n{seq}"),
            "botId": "a", "seq": seq, "kind": "notice", "turn": 1, "createdAt": at, "data": run("a", "Scout").1}})));
    }
    let lines: Vec<String> = build_chat(&app, &app.bots["a"], 200)
        .lines
        .iter()
        .map(|l| l.to_string().trim().to_owned())
        .filter(|l| !l.is_empty() && !l.starts_with('↑'))
        .collect();
    assert_eq!(
        lines,
        [
            "· Routine · Scout triage (14)",
            "· Routine · Digest",
            "· Routine · Scout (2)",
            "· Routine could not finish: no. Trying again in 1 minute.",
            "· Routine · Scout",
            "· Updated routine: Scout",
            "× Routine could not finish: old",
            "· Routine · Scout (3)",
        ]
    );
}

#[test]
fn a_reply_shows_the_message_it_answers() {
    let app = app_with_bots();
    let reply = Entry {
        id: "u".into(),
        seq: 2,
        turn: 2,
        kind: Kind::User,
        created_at: 0,
        data: serde_json::json!({"text": "why?", "replyTo": {"id": "e", "author": "a", "text": "## Plan\n- ready"}}),
    };
    let mut out = Built::default();
    entry_lines(&mut out, &app, &app.bots["a"], &reply, &HashMap::new(), 80);
    let text: Vec<String> = out.lines.iter().map(ToString::to_string).collect();
    assert_eq!(text[1], " ↳ “Plan”", "{text:?}");
    assert!(text[2].contains("why?"));

    // A bot's message quotes the same way (`send_message`'s `reply_to`).
    let answer = Entry {
        id: "r".into(),
        seq: 3,
        turn: 2,
        kind: Kind::Agent,
        created_at: 0,
        data: serde_json::json!({"text": "Because.", "final": true, "replyTo": {"id": "u", "author": "user", "text": "why?"}}),
    };
    let mut out = Built::default();
    entry_lines(&mut out, &app, &app.bots["a"], &answer, &HashMap::new(), 80);
    let text: Vec<String> = out.lines.iter().map(ToString::to_string).collect();
    assert_eq!(text[1], " ↳ “why?”", "{text:?}");
    assert!(text[2].contains("Because."));
}

#[tokio::test]
async fn a_calls_conversation_takes_what_the_host_sent_beyond_the_loaded_chat() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut app = App::new(crate::tui::net::Client::new("http://127.0.0.1:1", Some("fixture")), tx, String::new());
    app.on_msg(Msg::Event(
        json!({"type":"bot", "bot":{"id":"b", "name":"Mika", "cwd":"/w", "backend":"custom", "status":"idle"}}),
    ));
    app.on_msg(Msg::Event(
        json!({"type":"entry", "entry":{"id":"line", "botId":"b", "seq":9, "kind":"notice", "turn":1,
        "createdAt": 9, "data":{"text":"Old call", "callSeconds":30, "call":"c"}}}),
    ));
    let line = app.lane("b").into_iter().find(|e| e.id == "line").cloned().unwrap();
    let bot = app.bots["b"].clone();
    assert_eq!(call_lines(&app, &bot, &line), ["loading the call…"]);
    // Older than anything loaded here.
    let parse = |v: serde_json::Value| Entry::parse(&v).unwrap().1;
    app.call_entries.insert(
        "c".into(),
        vec![
            parse(json!({"id":"u", "botId":"b", "seq":2, "kind":"user", "turn":1, "createdAt":2,
            "data":{"text":"check git", "call":"c", "from":"voice"}})),
            parse(json!({"id":"a", "botId":"b", "seq":3, "kind":"agent", "turn":1, "createdAt":3,
            "data":{"text":"Clean.", "final":true, "call":"c"}})),
        ],
    );
    assert_eq!(call_lines(&app, &bot, &line), ["voice → bot: check git", "Mika: Clean."]);
}

#[tokio::test]
async fn a_turn_waiting_for_a_limit_says_when_it_resends_and_how_to_cancel() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let mut app = app_with_bots();
    let at = super::super::time::now_ms() + 3_600_000;
    let notice = |state: &str| {
        json!({"type":"entry", "entry":{"id":"n", "botId":"a", "seq":1, "kind":"notice", "turn":1,
            "data":{"text":"No agent in this bot's list could answer.", "style":"error",
                    "resend":{"at": at, "state": state}}}})
    };
    let shown = |app: &App| {
        let chat = build_chat(app, &app.bots["a"], 200);
        chat.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
    };
    app.on_msg(Msg::Event(notice("pending")));
    let when = when_future(at);
    assert!(shown(&app).contains(&format!("could answer. · Will resend at {when} · s cancels")), "{}", shown(&app));
    app.on_msg(Msg::Event(notice("cancelled")));
    assert!(shown(&app).contains("· Resend cancelled") && !shown(&app).contains("s cancels"));
    app.on_msg(Msg::Event(notice("sent")));
    assert!(shown(&app).contains(&format!("· Resent at {when}")), "{}", shown(&app));
}

#[test]
fn a_models_own_limit_reads_which_model_carries_on() {
    use serde_json::json;
    let entry = |switch: serde_json::Value| Entry {
        id: "m".into(),
        seq: 1,
        turn: 1,
        kind: Kind::Notice,
        created_at: 0,
        data: json!({"text": "Fable reached its weekly limit; Opus carries on (resets in 2 d).", "modelFallback": switch}),
    };
    let line = model_fallback_line(&entry(json!({"agent": "claude", "from": "Fable", "to": "Opus"})));
    assert_eq!(line.as_deref(), Some("Fable reached its weekly limit; Opus carries on"));
    let at = super::super::time::now_ms() + 86_400_000;
    let line = model_fallback_line(&entry(json!({"agent": "claude", "from": "Fable", "to": "Opus", "resetsAt": at})));
    let when = when_future(at);
    assert_eq!(line, Some(format!("Fable reached its weekly limit; Opus carries on · Usage resets {when}")));
    assert!(model_fallback_line(&entry(serde_json::Value::Null)).is_none());
}

#[tokio::test]
async fn a_new_session_is_a_rule_across_the_chat() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let mut app = app_with_bots();
    app.on_msg(Msg::Event(
        json!({"type":"entry", "entry":{"id":"new", "botId":"a", "seq":1, "kind":"notice", "turn":1,
        "data":{"text":"New session", "newSession":true}}}),
    ));
    let chat = build_chat(&app, &app.bots["a"], 40);
    let line = chat.lines.iter().map(ToString::to_string).find(|l| l.contains("New session")).expect("the divider");
    assert_eq!(line, format!("{} New session {}", "─".repeat(13), "─".repeat(14)));
}

/// A translated label of wide characters takes two columns each: the rule still ends flush with the chat.
#[test]
fn a_wide_divider_label_keeps_the_rule_to_its_width() {
    let line = divider("新會話", 20);
    assert_eq!(md::width(&line), 20, "{line}");
}

#[tokio::test]
async fn a_members_line_about_its_task_reads_from_its_marker_not_the_english_text() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let mut app = app_with_bots();
    app.on_msg(Msg::Event(
        json!({"type":"entry", "entry":{"id":"done", "botId":"a", "seq":1, "kind":"agent", "turn":1,
        "data":{"author":"a", "text":"fallback text", "final":true,
                "groupTask":{"bot":"a", "task":"t1", "title":"Ship the fix", "status":"done",
                             "summary":"Patched auth.rs."}}}}),
    ));
    let chat = build_chat(&app, &app.bots["a"], 80);
    let text = chat.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
    assert!(text.contains("Finished: Ship the fix") && text.contains("Patched auth.rs."), "{text}");
    assert!(!text.contains("fallback text"), "{text}");
}

#[tokio::test]
async fn a_sent_plan_draws_its_command_as_a_capsule() {
    use crate::tui::app::Msg;
    use serde_json::json;
    let mut app = app_with_bots();
    app.selected = Some("a".into());
    app.plan_threads = true;
    app.on_msg(Msg::Event(json!({"type":"entry", "entry":{"id":"asked", "botId":"a", "seq":1, "kind":"user",
        "data":{"text":"/plan the launch", "plan":true}}})));
    let chat = build_chat(&app, &app.bots["a"], 80);
    let bold = |text: &str| {
        let span = chat.lines.iter().flat_map(|l| &l.spans).find(|s| s.content.contains(text)).expect(text);
        span.style.add_modifier.contains(Modifier::BOLD)
    };
    assert!(bold("/plan"), "the capsule");
    assert!(!bold("the launch"), "the topic stays text");
}
