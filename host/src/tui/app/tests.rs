use super::*;
use crate::tui::manage::Scroll;

#[tokio::test]
async fn routines_keep_the_chat_draft_until_the_user_returns_to_chat() {
    use crate::tui::manage::DetailsPage;
    use crossterm::event::{KeyCode, KeyEvent};

    let mut app = test_app();
    app.selected = Some("b".into());
    app.drafts.insert("b".into(), Editor::with("My unfinished message"));
    app.overlays.push(Overlay::Details(DetailsPage {
        bot: "b".into(),
        routines: Some(Vec::new()),
        ..Default::default()
    }));

    app.on_key(KeyEvent::from(KeyCode::Char('c')));
    assert!(matches!(app.overlays.last(), Some(Overlay::Details(_))));
    assert_eq!(app.drafts["b"].text, "My unfinished message");

    app.on_key(KeyEvent::from(KeyCode::Char('n')));
    assert!(matches!(app.overlays.last(), Some(Overlay::Routine(_))));
    assert_eq!(app.drafts["b"].text, "My unfinished message");
}

#[tokio::test]
async fn a_follow_up_sits_above_the_routines_and_x_cancels_it() {
    use crate::tui::manage::{DetailsPage, Reply};
    use crossterm::event::{KeyCode, KeyEvent};

    fn list(app: &App) -> &DetailsPage {
        let Some(Overlay::Details(l)) = app.overlays.last() else { panic!("the routines are open") };
        l
    }

    let mut app = test_app();
    app.selected = Some("b".into());
    app.overlays.push(Overlay::Details(DetailsPage {
        bot: "b".into(),
        routines: Some(vec![json!({"id": "r", "name": "Morning", "enabled": true, "triggers": []})]),
        follow_ups: vec![json!({"id": "f", "botId": "b", "at": 0, "note": "Check the build"})],
        ..Default::default()
    }));

    // On the follow-up, a routine's keys leave it and the routine alone.
    app.on_key(KeyEvent::from(KeyCode::Char(' ')));
    assert_eq!(list(&app).follow_ups.len(), 1);
    assert_eq!(list(&app).routines.as_ref().unwrap()[0]["enabled"], true);

    // x asks the host; the row stays until it answers, and a cancel that failed leaves it there.
    app.on_key(KeyEvent::from(KeyCode::Char('x')));
    assert_eq!(list(&app).follow_ups.len(), 1);
    app.on_sheet_reply(Reply::FollowUpCancelled("b".into()), Err("the computer is unreachable".into()));
    assert_eq!(list(&app).follow_ups.len(), 1, "it still waits on the host");
    assert_eq!(app.hint.as_ref().map(|(text, _)| text.as_str()), Some("the computer is unreachable"));

    // Dropped on the host: the list it answers has the routine alone, which is picked now.
    app.on_sheet_reply(Reply::FollowUpCancelled("b".into()), Ok(json!({"ok": true})));
    assert_eq!(app.hint.as_ref().map(|(text, _)| text.as_str()), Some("Follow-up cancelled"));
    let listing = json!({"routines": [{"id": "r", "name": "Morning", "enabled": true, "triggers": []}], "followUps": [], "runs": []});
    app.on_sheet_reply(Reply::Routines("b".into()), Ok(listing));
    assert_eq!(list(&app).follow_ups.len(), 0);
    assert_eq!(list(&app).cursor, 0, "the routine below is picked now");

    // On the routine, x asks before deleting it.
    app.on_key(KeyEvent::from(KeyCode::Char('x')));
    assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
}

#[tokio::test]
async fn a_reload_keeps_the_cursor_on_the_row_it_picked() {
    use crate::tui::manage::{DetailsPage, Reply};

    fn list(app: &mut App) -> &mut DetailsPage {
        let Some(Overlay::Details(l)) = app.overlays.last_mut() else { panic!("the routines are open") };
        l
    }
    /// The listing comes again with these follow-ups above the two routines: the id of the row then picked.
    fn reload(app: &mut App, follow_ups: &[&str]) -> String {
        let follow_ups: Vec<Value> = follow_ups.iter().map(|id| json!({"id": id, "note": "Check the build"})).collect();
        let listing = json!({"routines": [{"id": "r1"}, {"id": "r2"}], "followUps": follow_ups, "runs": []});
        app.on_sheet_reply(Reply::Routines("b".into()), Ok(listing));
        list(app).picked(BotWork::default()).map(|row| row.id().to_owned()).unwrap_or_default()
    }

    let mut app = test_app();
    app.overlays.push(Overlay::Details(DetailsPage { bot: "b".into(), ..Default::default() }));
    reload(&mut app, &["f"]);
    list(&mut app).cursor = 1;
    // The follow-up above began: `r` or space must not act on the next routine.
    assert_eq!(reload(&mut app, &[]), "r1");
    // The bot set two more, listed above the routines: `x` must not cancel one of them.
    assert_eq!(reload(&mut app, &["g", "h"]), "r1");
    // The picked follow-up itself began: the cursor stays where it was, on a row that exists.
    list(&mut app).cursor = 0;
    assert_eq!(reload(&mut app, &["h"]), "h");
    assert_eq!(reload(&mut app, &[]), "r1");
}

#[tokio::test]
async fn the_dev_servers_sheet_offers_what_each_server_allows() {
    use crate::tui::manage::DevServersSheet;
    use crossterm::event::{KeyCode, KeyEvent};

    fn sheet(app: &App) -> &DevServersSheet {
        let Some(Overlay::DevServers(sheet)) = app.overlays.last() else { panic!("the sheet is open") };
        sheet
    }

    let failed = json!({"id": "a", "name": "web", "command": "npm run dev", "folder": "/site", "status": "failed",
        "ports": [], "startedAt": null, "exitCode": 3, "managed": true});
    let shell = json!({"id": "detected:9", "name": "node", "command": "node", "folder": null, "status": "running",
        "ports": [{"port": 5173, "local": "http://localhost:5173", "remote": []}], "startedAt": null, "exitCode": null,
        "managed": false});
    let mut app = test_app();
    let bot = json!({"id": "b", "name": "Bot", "devServers": [failed, shell]});
    app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot with servers parses"));
    app.selected = Some("b".into());
    assert_eq!(app.bots["b"].dev_servers.len(), 2, "what the host sends decodes");

    app.open_dev_servers();
    assert_eq!(sheet(&app).selected, 0);

    // Enter on one that failed reads why, and its log says how it ended.
    app.on_key(KeyEvent::from(KeyCode::Enter));
    let logs = sheet(&app).logs.as_ref().expect("the log opened");
    assert_eq!(logs.detail, "npm run dev · Exit code 3");
    app.on_key(KeyEvent::from(KeyCode::Char('r')));
    assert!(sheet(&app).logs.is_some(), "a refresh stays in the log");
    app.on_key(KeyEvent::from(KeyCode::Esc));
    assert!(sheet(&app).logs.is_none(), "esc goes back to the list");

    // One started through the shell has no log to read.
    app.on_key(KeyEvent::from(KeyCode::Down));
    assert_eq!(sheet(&app).selected, 1);
    app.on_key(KeyEvent::from(KeyCode::Char('l')));
    assert!(sheet(&app).logs.is_none());

    // Attached from elsewhere, its address shows instead of a browser opening here.
    app.on_this_computer = false;
    app.on_key(KeyEvent::from(KeyCode::Enter));
    let (hint, _) = app.hint.as_ref().expect("a hint shows");
    assert!(hint.starts_with("http://localhost:5173 · "), "{hint}");

    app.on_key(KeyEvent::from(KeyCode::Esc));
    assert!(app.overlays.is_empty());
}

#[test]
fn fuzzy_is_a_subsequence_match() {
    assert!(fuzzy("rx", &["Rex"]));
    assert!(fuzzy("", &["anything"]));
    assert!(!fuzzy("xr", &["Rex"]));
    assert!(fuzzy("web", &["Rex", "~/mycode/web"]));
}

#[test]
fn a_path_starts_at_home_only_inside_the_home_folder() {
    assert_eq!(tilde("/Users/me/code", "/Users/me"), "~/code");
    assert_eq!(tilde("/Users/me", "/Users/me/"), "~");
    assert_eq!(tilde(r"C:\Users\me\code", r"C:\Users\me"), r"~\code");
    assert_eq!(tilde("/Users/me2/x", "/Users/me"), "/Users/me2/x", "another folder that only starts the same");
    assert_eq!(tilde("/srv/app", ""), "/srv/app");
}

#[tokio::test]
async fn the_chat_on_screen_is_marked_read() {
    let mut app = test_app();
    let bot = Bot::parse(&json!({"id": "b", "name": "Bot", "unread": 2})).expect("a bot with an id parses");
    app.bots.insert("b".into(), bot);
    app.selected = Some("b".into());
    (app.width, app.term_focused) = (Width::Wide, true);
    app.tick();
    assert!(!app.reading.contains_key("b"), "nothing is sent while offline");
    app.online = true;
    app.tick();
    assert!(matches!(app.reading.get("b"), Some(Receipt::Sent)));
    // A receipt that fails waits a moment, then goes again, so the dot can't stay stuck.
    app.on_msg(Msg::Reply(After::Read("b".into()), Err("offline".into())));
    assert_eq!(app.chat_to_mark(), None, "not resent on the next tick");
    assert!(app.hint.is_none(), "a background receipt shows no error");
    app.reading.insert("b".into(), Receipt::RetryAt(Instant::now()));
    assert_eq!(app.chat_to_mark().as_deref(), Some("b"));
}

#[tokio::test]
async fn r_on_a_picked_message_replies_to_it() {
    let mut app = test_app();
    app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "Bot"})).expect("a bot with an id parses"));
    app.selected = Some("b".into());
    for (seq, kind) in [(1, "user"), (2, "agent")] {
        let v = json!({"botId": "b", "id": format!("e{seq}"), "seq": seq, "turn": 1, "kind": kind,
            "data": {"text": "hi", "final": true}});
        let (bot, e) = Entry::parse(&v).expect("a full entry parses");
        app.entries.entry(bot).or_default().insert(e.seq, e);
    }
    app.step_pick(0);
    assert_eq!(app.pick.as_deref(), Some("e2"), "a fresh pick is the newest message");
    app.step_pick(-1);
    let r = crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Char('r'));
    assert!(app.pick_key(r));
    assert_eq!(app.reply.as_deref(), Some("e1"));
    assert_eq!(app.replying_to().map(Entry::quoted).as_deref(), Some("hi"));
    assert!(app.typing && app.pick.is_none());
}

#[tokio::test]
async fn q_on_a_picked_quote_picks_the_quoted_message() {
    let mut app = test_app();
    app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "Bot"})).expect("a bot with an id parses"));
    app.selected = Some("b".into());
    let messages = [
        (1, "user", json!({"text": "why?"})),
        (
            2,
            "agent",
            json!({"text": "Because.", "final": true, "replyTo": {"id": "e1", "author": "user", "text": "why?"}}),
        ),
        (
            3,
            "agent",
            json!({"text": "Late.", "final": true, "replyTo": {"id": "gone", "author": "user", "text": "old"}}),
        ),
    ];
    for (seq, kind, data) in messages {
        let v = json!({"botId": "b", "id": format!("e{seq}"), "seq": seq, "turn": 1, "kind": kind, "data": data});
        let (bot, e) = Entry::parse(&v).expect("a full entry parses");
        app.entries.entry(bot).or_default().insert(e.seq, e);
    }
    let q = crossterm::event::KeyEvent::from(crossterm::event::KeyCode::Char('q'));
    app.pick = Some("e2".into());
    assert!(app.pick_key(q));
    assert_eq!(app.pick.as_deref(), Some("e1"), "the quoted message is picked, so it comes on screen");
    assert!(app.pick_key(q), "q never quits while a message is picked");
    assert_eq!(app.pick.as_deref(), Some("e1"), "a message that quotes nothing stays picked");
    app.pick = Some("e3".into());
    assert!(app.pick_key(q));
    assert_eq!(app.pick.as_deref(), Some("e3"), "a quote of a message that isn't loaded stays put");
}

#[tokio::test]
async fn a_calls_messages_hide_behind_its_line() {
    let mut app = test_app();
    let messages = [
        (1, "user", json!({"text": "spoken", "call": "c"})),
        (2, "agent", json!({"text": "reply", "final": true, "call": "c"})),
        (3, "user", json!({"text": "on a live call", "call": "live"})),
        (4, "agent", json!({"text": "log.txt (3 bytes)", "final": true, "files": [{"name": "log.txt"}], "call": "c"})),
        (5, "notice", json!({"text": "Release plan", "callSeconds": 26, "call": "c"})),
    ];
    for (seq, kind, data) in messages {
        let v = json!({"botId": "b", "id": format!("e{seq}"), "seq": seq, "turn": 1, "kind": kind, "data": data});
        let (bot, e) = Entry::parse(&v).expect("a full entry parses");
        app.entries.entry(bot).or_default().insert(e.seq, e);
    }
    let shown: Vec<&str> = app.lane("b").iter().map(|e| e.id.as_str()).collect();
    assert_eq!(shown, ["e4", "e5"], "a call's messages hide, also while it lasts (on another device); a file stays");
    assert!(app.lane("b").last().is_some_and(|e| e.unfolds()), "the call's line opens its conversation");
}

#[tokio::test]
async fn lead_role_opens_from_the_keyboard_and_badge_without_changing_selection() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::{Terminal, backend::TestBackend};
    let mut app = test_app();
    for (id, lead) in [("lead", true), ("other", false)] {
        app.bots.insert(id.into(), Bot::parse(&json!({"id": id, "name": id, "lead": lead})).expect("valid bot"));
    }
    app.selected = Some("other".into());
    app.on_key(KeyEvent::from(KeyCode::Char('I')));
    assert!(app.overlays.is_empty(), "ordinary bots have no lead explanation");
    app.selected = Some("lead".into());
    app.on_key(KeyEvent::from(KeyCode::Char('I')));
    assert!(matches!(app.overlays.last(), Some(Overlay::LeadAgent(_))));
    app.on_key(KeyEvent::from(KeyCode::Esc));
    assert!(app.overlays.is_empty());
    app.selected = Some("other".into());
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
    terminal.draw(|frame| crate::tui::view::draw(frame, &mut app)).expect("draw roster");
    let badge = app.hits.clicks.iter().find(|(_, hit)| matches!(hit, Click::LeadAgent)).expect("lead badge").0;
    assert_eq!(terminal.backend().buffer()[(badge.x, badge.y)].symbol(), "★", "the click lands on the star");
    app.on_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: badge.x,
        row: badge.y,
        modifiers: KeyModifiers::NONE,
    });
    assert!(matches!(app.overlays.last(), Some(Overlay::LeadAgent(_))));
    assert_eq!(app.selected.as_deref(), Some("other"));
    app.on_key(KeyEvent::from(KeyCode::Enter));
    assert!(app.overlays.is_empty());
}

#[tokio::test]
async fn the_settings_form_scrolls_to_keep_the_focused_field_in_sight() {
    use ratatui::{Terminal, backend::TestBackend};
    let mut app = test_app();
    app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "backend": "claude"})).expect("valid bot"));
    app.selected = Some("b".into());
    app.edit_bot();
    let mut drawn = |field: usize| {
        let Some(Overlay::Form(f)) = app.overlays.last_mut() else { panic!("the editor opens") };
        f.field = field;
        let mut terminal = Terminal::new(TestBackend::new(100, 44)).expect("terminal");
        terminal.draw(|frame| crate::tui::view::draw(frame, &mut app)).expect("draw the form");
        terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect::<String>()
    };
    assert!(!drawn(0).contains("Skills"), "more fields than the form has rows");
    assert!(drawn(FIELDS.len() - 1).contains("Skills"), "scrolled to the focused one");
}

#[tokio::test]
async fn a_long_field_help_wraps_to_a_second_row() {
    use ratatui::{Terminal, backend::TestBackend};
    let mut app = test_app();
    let bot = json!({"id": "b", "name": "B", "backend": "claude", "compaction": "early",
        "compactionTokens": {"min": 50_000, "max": 960_000, "step": 10_000, "presets": [100_000]}});
    app.bots.insert("b".into(), Bot::parse(&bot).expect("valid bot"));
    app.selected = Some("b".into());
    app.edit_bot();
    let Some(Overlay::Form(f)) = app.overlays.last_mut() else { panic!("the editor opens") };
    f.field = FIELDS.iter().position(|x| *x == Field::Compaction(Scope::Chat)).expect("a compaction field");
    let mut terminal = Terminal::new(TestBackend::new(100, 44)).expect("terminal");
    terminal.draw(|frame| crate::tui::view::draw(frame, &mut app)).expect("draw the form");
    let drawn = terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect::<String>();
    assert!(drawn.contains("50K–960K"), "the sizes one can type, after a description longer than a row");
}

#[test]
fn update_notices_name_the_side_that_needs_updating() {
    use crate::compat::Mismatch;
    assert_eq!(
        mismatch_text(&Mismatch::UpdateApp { minimum: "2.46.3".into() }, "Office Mac"),
        "Update this app: The app on this computer needs to be 2.46.3 or newer (Office Mac requires it)."
    );
    assert_eq!(
        mismatch_text(&Mismatch::UpdateHost { version: "2.20.0".into(), minimum: "2.46.3".into() }, "Office Mac"),
        "Update Codync: Codync on Office Mac is 2.20.0; that computer needs Codync 2.46.3 or newer. ^k → Check for updates"
    );
}

#[tokio::test]
async fn an_open_thread_with_a_white_or_red_dot_is_marked_seen_once_and_amber_waits() {
    let mut app = test_app();
    let work = |dot: &str| {
        json!({"type": "bot", "bot": {"id": "b", "name": "B", "work": [{"id": "i", "title": "Ship",
            "status": "failed", "thread": "thread-1", "origin": "user", "dot": dot}]}})
    };
    app.on_msg(Msg::Event(work("needsYou")));
    app.online = true;
    app.overlays.push(Overlay::Thread(crate::tui::manage::ThreadSheet::new("b".into(), "i".into(), "thread-1".into())));
    assert_eq!(app.thread_to_mark(), None, "amber waits for the answer");
    app.on_msg(Msg::Event(work("failed")));
    assert_eq!(app.thread_to_mark().as_deref(), Some("thread-1"));
    app.tick();
    assert!(app.reading.contains_key("thread-1"));
    assert_eq!(app.thread_to_mark(), None, "marked once, not on every tick");
    // A receipt that fails waits a moment, then goes again.
    app.on_msg(Msg::Reply(After::Read("thread-1".into()), Err("offline".into())));
    assert_eq!(app.thread_to_mark(), None, "not resent on the next tick");
    app.reading.insert("thread-1".into(), Receipt::RetryAt(Instant::now()));
    assert_eq!(app.thread_to_mark().as_deref(), Some("thread-1"));
}

#[tokio::test]
async fn install_is_offered_only_when_it_can_help() {
    use crossterm::event::{KeyCode, KeyEvent};
    use ratatui::{Terminal, backend::TestBackend};
    let mut app = test_app();
    app.error = Some(crate::tui::net::NOT_INSTALLED.into());
    assert!(app.offers_install(), "no host here: installing starts one");
    // Another user's host holds the port and refuses this user's token: a new install can't take the port.
    app.error = Some(crate::tui::net::token_refused());
    assert!(!app.offers_install());
    app.on_key(KeyEvent::from(KeyCode::Char('I')));
    assert!(app.hint.is_none(), "I starts no install");
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
    terminal.draw(|frame| crate::tui::view::draw(frame, &mut app)).expect("draw roster");
    let lines: String = terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect();
    assert!(lines.contains("isn't yours"), "{lines}");
    assert!(!lines.contains("Press I"), "{lines}");
    app.on_this_computer = false;
    app.error = Some(crate::tui::net::NOT_INSTALLED.into());
    assert!(!app.offers_install(), "another computer's host isn't installed from here");
}

#[tokio::test]
async fn a_both_memories_confirm_turns_its_memory_on_only_when_confirmed() {
    use crossterm::event::{KeyCode, KeyEvent};

    let (base, mut requests) = recording_host().await;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
    let ask = |turn_on| {
        Overlay::Confirm(Confirm {
            title: String::new(),
            detail: String::new(),
            note: String::new(),
            button: "Turn on",
            act: ConfirmAct::KeepBothMemories { bot: "b".into(), turn_on },
            scroll: Scroll::default(),
        })
    };

    app.overlays.push(ask(BothOn::Codync));
    app.overlay_key(KeyEvent::from(KeyCode::Enter));
    let mut sent = [next_request(&mut requests).await, next_request(&mut requests).await];
    sent.sort();
    assert!(sent[0].starts_with("POST /api/track") && sent[0].contains(r#""confirmed":true"#), "{sent:?}");
    assert!(sent[1].starts_with("POST /api/updateBot") && sent[1].contains(r#""codyncMemory":true"#), "{sent:?}");

    app.overlays.push(ask(BothOn::Harness));
    app.overlay_key(KeyEvent::from(KeyCode::Esc));
    let sent = next_request(&mut requests).await;
    assert!(sent.starts_with("POST /api/track") && sent.contains(r#""confirmed":false"#), "{sent}");
    let more = tokio::time::timeout(Duration::from_millis(300), requests.recv()).await;
    assert!(more.is_err(), "Cancel changes nothing: {more:?}");
    assert!(app.overlays.is_empty());
}

/// `u` goes through the roster only: what two bots say to each other isn't unread, a card in their conversation
/// still waits (`!`).
#[tokio::test]
async fn a_jump_enters_a_conversation_of_two_bots_only_for_a_card() {
    let mut app = test_app();
    let conversation = |status: &str| {
        Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "Ada ⇄ Bo", "kind": "group", "members": ["a"],
            "status": status, "unread": 2, "conversation": {}}}))
    };
    app.on_msg(conversation("idle"));
    app.jump(Mark::Unread);
    assert_eq!(app.selected, None, "its messages aren't the user's to catch up on");
    app.on_msg(conversation("working"));
    app.jump(Mark::Work);
    assert_eq!(app.selected, None);
    app.on_msg(conversation("needsYou"));
    app.jump(Mark::Need);
    assert_eq!(app.selected.as_deref(), Some("c"));
}

#[tokio::test]
async fn a_grant_requests_card_is_allowed_with_a_and_declined_with_d() {
    use crossterm::event::{KeyCode, KeyEvent};
    let card = |id: &str, action_kind: &str| {
        let v = json!({"botId": "lead", "id": id, "seq": 1, "turn": 1, "kind": "permission",
            "data": {"title": "lead on laptop asks to use this computer: Files", "status": "pending", "action": "a1",
                "actionKind": action_kind, "options": [{"optionId": "allow", "name": "", "kind": "allow_once"},
                {"optionId": "deny", "name": "", "kind": "reject_once"}]}});
        Entry::parse(&v).expect("a full entry parses").1
    };
    for (key, option) in [('d', "deny"), ('a', "allow")] {
        let mut app = test_app();
        app.bots.insert("lead".into(), Bot::parse(&json!({"id": "lead", "name": "Lead"})).expect("a bot"));
        app.selected = Some("lead".into());
        let e = card("g", "remoteGrant");
        assert!(e.is_grant_request());
        app.entries.entry("lead".into()).or_default().insert(e.seq, e);
        app.on_key(KeyEvent::from(KeyCode::Char(key)));
        assert_eq!(app.answering.get("g").map(String::as_str), Some(option), "{key}");
    }
    assert!(card("j", "groupJoin").is_grant_request(), "nor is taking part in a group a call to allow once");
    assert!(!card("c", "devServer").is_grant_request(), "another action's card keeps y / n");
}
