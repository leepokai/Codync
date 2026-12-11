//! A bot that manages the team, through a real host and its `manage` MCP process: the approval card that shows a
//! change in full, the new bot's record of who made it, and a change the user denies.

use common::host::Host;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

async fn wait(host: &Host, bot: &str, found: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let history = host.call("history", json!({"botId": bot})).await;
        if let Some(entry) = history["entries"].as_array().expect("entries is a list").iter().find(|e| found(e)) {
            return entry.clone();
        }
        assert!(Instant::now() < deadline, "{bot}: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Has the fixture lead call `tool` with `args`, answers its approval card with `option`, and returns its reply.
async fn manage(host: &Host, lead: &str, tool: &str, args: &Value, option: &str, check: impl Fn(&str)) -> String {
    host.call("send", json!({"botId": lead, "text": format!("MANAGE {tool} {args}")})).await;
    let card = wait(host, lead, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    check(card["data"]["detail"].as_str().expect("detail is a string"));
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": option})).await;
    let reply =
        wait(host, lead, |e| e["kind"] == "agent" && e["data"]["final"] == true && e["turn"] == card["turn"]).await;
    reply["data"]["text"].as_str().expect("text is a string").to_owned()
}

#[tokio::test]
async fn a_lead_creates_a_bot_the_user_allowed_and_not_one_change_they_denied() {
    let host = Host::start().await;
    let lead = host.fixture_bot("Lead", "team_agent.py", "").await;
    host.call("updateBot", json!({"id": lead, "manageTeam": true})).await;

    let routine = json!({"name": "Scan", "instruction": "Scan for vulnerabilities", "triggers": [{"type": "interval", "seconds": 1800}]});
    let args = json!({"name": "Security Analyst", "instructions": "Reviews code for vulnerabilities.", "agent": "claude",
        "routines": [routine]});
    let reply = manage(&host, &lead, "create_bot", &args, "allow", |detail| {
        for line in [
            "Name: Security Analyst",
            "Agent: claude",
            "Mode: auto",
            "Manage the team: true",
            "Instructions:\nReviews code for vulnerabilities.",
            "• Scan (Every 30 minutes): Scan for vulnerabilities",
        ] {
            assert!(detail.contains(line), "{line:?} not in {detail}");
        }
    })
    .await;
    let made: Value = serde_json::from_str(reply.strip_prefix("Done: ").unwrap_or_else(|| panic!("{reply}"))).unwrap();
    let id = made["bot"]["id"].as_str().unwrap();
    wait(&host, &lead, |e| e["data"]["text"] == "Created bot Security Analyst").await;
    let bot = |sync: &Value| sync["bots"].as_array().unwrap().iter().find(|b| b["id"] == id).cloned().unwrap();
    let analyst = bot(&host.snapshot().await);
    assert_eq!(
        (&analyst["createdBy"], &analyst["mode"], &analyst["manageTeam"]),
        (&json!(lead), &json!("auto"), &json!(true))
    );
    assert_eq!(host.call("routines", json!({"botId": id})).await["routines"][0]["name"], "Scan");

    let reply = manage(&host, &lead, "update_bot", &json!({"botId": id, "hidden": true}), "deny", |detail| {
        assert_eq!(detail, "Hidden: true");
    })
    .await;
    assert!(reply.starts_with("Refused: ") && reply.contains("didn't allow"), "{reply}");
    assert_eq!(bot(&host.snapshot().await)["hidden"], false);

    // The lead changes its own model: the turn that asked for it finishes, then the agent starts afresh.
    let reply = manage(&host, &lead, "update_bot", &json!({"botId": lead, "model": "fixture-2"}), "allow", |detail| {
        assert_eq!(detail, "Model: fixture-2");
    })
    .await;
    assert!(reply.starts_with("Done: "), "{reply}");
    // Its next message opens a new session, and the chat says nothing about it.
    let new_sessions = || host.log(&lead, "sessions.jsonl").iter().filter(|r| r["method"] == "session/new").count();
    let before = new_sessions();
    host.reply(&lead, "hi").await;
    assert_eq!(new_sessions(), before + 1);
    let sync = host.snapshot().await;
    let lead_bot = sync["bots"].as_array().unwrap().iter().find(|b| b["id"] == lead).unwrap();
    assert_eq!(lead_bot["model"], "fixture-2");

    // Only a bot's `create_bot` records a creator: a client's `createBot` can't claim one.
    let mine = json!({"name": "Mine", "backend": "custom", "command": "unused", "connectors": [], "createdBy": lead});
    let mine = host.call("createBot", mine).await["bot"]["id"].as_str().unwrap().to_owned();
    assert!(
        host.snapshot().await["bots"].as_array().unwrap().iter().any(|b| b["id"] == mine && b["createdBy"].is_null())
    );
}

/// A change the user overtook in a client while its card waited isn't made, even when allowed: their edit stays.
#[tokio::test]
async fn a_change_whose_card_went_stale_is_refused_when_allowed() {
    let host = Host::start().await;
    let lead = host.fixture_bot("Lead", "team_agent.py", "").await;
    host.call("updateBot", json!({"id": lead, "manageTeam": true})).await;
    let dev = host.fixture_bot("Dev", "team_agent.py", "").await;

    let args = json!({"botId": dev, "instructions": "Writes code."});
    host.call("send", json!({"botId": lead, "text": format!("MANAGE update_bot {args}")})).await;
    let card = wait(&host, &lead, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    host.call("updateBot", json!({"id": dev, "description": "Reviews code."})).await;
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let reply =
        wait(&host, &lead, |e| e["kind"] == "agent" && e["data"]["final"] == true && e["turn"] == card["turn"]).await;
    let reply = reply["data"]["text"].as_str().unwrap();
    assert!(
        reply.starts_with("Refused: The user or another bot changed Dev while your approval card waited"),
        "{reply}"
    );
    let sync = host.snapshot().await;
    let dev_bot = sync["bots"].as_array().unwrap().iter().find(|b| b["id"] == dev).unwrap();
    assert_eq!(dev_bot["description"], "Reviews code.");
}

/// A manager lists local groups and creates and changes them through cards; a read needs no card.
#[tokio::test]
async fn a_lead_manages_local_groups_with_cards() {
    let host = Host::start().await;
    let lead = host.fixture_bot("Lead", "team_agent.py", "").await;
    host.call("updateBot", json!({"id": lead, "manageTeam": true})).await;
    let new_bot = |name: &'static str| {
        let host = &host;
        async move {
            host.call("createBot", json!({"name": name, "backend": "custom", "command": "unused"})).await["bot"]["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let ada = new_bot("Ada").await;
    let ben = new_bot("Ben").await;

    host.call("send", json!({"botId": lead, "text": "MANAGE list_groups {}"})).await;
    let reply = wait(&host, &lead, |e| {
        e["kind"] == "agent"
            && e["data"]["final"] == true
            && e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Done: {\"groups\""))
    })
    .await;
    assert_eq!(reply["data"]["text"], "Done: {\"groups\":[]}", "{reply}");

    // A group with no topic still builds (Allow), and asking for the same members again reopens it
    // under its real name rather than making a duplicate.
    let no_topic = json!({"name": "Pair", "members": [lead, ben]});
    let reply = manage(&host, &lead, "create_group", &no_topic, "allow", |detail| {
        assert_eq!(detail, "Name: Pair\nMembers: Lead, Ben");
    })
    .await;
    let pair: Value = serde_json::from_str(reply.strip_prefix("Done: ").unwrap_or_else(|| panic!("{reply}"))).unwrap();
    assert_eq!(pair["group"]["topic"], "");
    wait(&host, &lead, |e| e["data"]["text"] == "Created group Pair").await;
    let reopen = json!({"name": "Other", "members": [lead, ben]});
    let reply = manage(&host, &lead, "create_group", &reopen, "allow", |detail| {
        assert_eq!(detail, "Name: Pair\nMembers: Lead, Ben");
    })
    .await;
    let reopened: Value =
        serde_json::from_str(reply.strip_prefix("Done: ").unwrap_or_else(|| panic!("{reply}"))).unwrap();
    assert_eq!(reopened["group"]["id"], pair["group"]["id"]);
    assert_eq!(reopened["group"]["name"], "Pair", "the real group name comes back");
    wait(&host, &lead, |e| e["data"]["text"] == "Opened group Pair").await;

    let made_args = json!({"name": "Crew", "topic": "Ship it", "members": [lead, ada]});
    let reply = manage(&host, &lead, "create_group", &made_args, "allow", |detail| {
        assert_eq!(detail, "Name: Crew\nTopic: Ship it\nMembers: Lead, Ada");
    })
    .await;
    let made: Value = serde_json::from_str(reply.strip_prefix("Done: ").unwrap_or_else(|| panic!("{reply}"))).unwrap();
    let group = made["group"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["group"]["topic"], "Ship it");
    wait(&host, &lead, |e| e["data"]["text"] == "Created group Crew").await;
    let row = |sync: &Value| sync["bots"].as_array().unwrap().iter().find(|b| b["id"] == group).cloned().unwrap();
    assert_eq!(row(&host.snapshot().await)["kind"], "group");

    let changed_args = json!({"groupId": group, "name": "Squad", "addMembers": [ben], "removeMembers": [ada]});
    let reply = manage(&host, &lead, "update_group", &changed_args, "allow", |detail| {
        assert_eq!(detail, "Name: Squad\nMembers: Lead, Ben");
    })
    .await;
    let changed: Value =
        serde_json::from_str(reply.strip_prefix("Done: ").unwrap_or_else(|| panic!("{reply}"))).unwrap();
    assert_eq!(changed["group"]["name"], "Squad");
    let ids: Vec<&str> =
        changed["group"]["members"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [lead.as_str(), ben.as_str()]);
    wait(&host, &lead, |e| e["data"]["text"] == "Updated Crew: name, members").await;

    // Passing the same members in the same order with a name change updates only the name;
    // changing member order updates the roster order.
    let rename_same_members = json!({"groupId": group, "name": "Squad2", "members": [lead, ben]});
    let reply = manage(&host, &lead, "update_group", &rename_same_members, "allow", |detail| {
        assert_eq!(detail, "Name: Squad2");
    })
    .await;
    assert!(reply.starts_with("Done: "), "{reply}");
    wait(&host, &lead, |e| e["data"]["text"] == "Updated Squad: name").await;

    let reorder = json!({"groupId": group, "members": [ben, lead]});
    let reply = manage(&host, &lead, "update_group", &reorder, "allow", |detail| {
        assert_eq!(detail, "Members: Ben, Lead");
    })
    .await;
    let reordered: Value =
        serde_json::from_str(reply.strip_prefix("Done: ").unwrap_or_else(|| panic!("{reply}"))).unwrap();
    let reordered_ids: Vec<&str> =
        reordered["group"]["members"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(reordered_ids, [ben.as_str(), lead.as_str()]);
    wait(&host, &lead, |e| e["data"]["text"] == "Updated Squad2: members").await;

    let denied = json!({"groupId": group, "name": "Nope"});
    let reply = manage(&host, &lead, "update_group", &denied, "deny", |detail| {
        assert_eq!(detail, "Name: Nope");
    })
    .await;
    assert!(reply.starts_with("Refused: ") && reply.contains("didn't allow"), "{reply}");
    assert_eq!(row(&host.snapshot().await)["name"], "Squad2");

    host.call("send", json!({"botId": lead, "text": "MANAGE list_groups {}"})).await;
    let reply = wait(&host, &lead, |e| {
        e["kind"] == "agent"
            && e["data"]["final"] == true
            && e["data"]["text"].as_str().is_some_and(|t| t.contains("\"name\":\"Squad2\""))
    })
    .await;
    let text = reply["data"]["text"].as_str().unwrap();
    assert!(text.contains("\"topic\":\"Ship it\""), "{text}");
    assert!(!text.contains("\"messages\""), "{text}");
}

/// A change whose wait ends without an answer ends its card too, and changes nothing.
#[tokio::test]
async fn a_card_ends_when_its_turn_stops_or_its_call_is_dropped() {
    let host = Host::start().await;
    let lead = host.fixture_bot("Lead", "team_agent.py", "").await;
    host.call("updateBot", json!({"id": lead, "manageTeam": true})).await;
    let card = |title: &'static str| move |e: &Value| e["kind"] == "permission" && e["data"]["title"] == title;
    let named = |sync: &Value, name: &str| sync["bots"].as_array().unwrap().iter().any(|b| b["name"] == name);

    // The user stops the turn: the card is cancelled and the tool refused.
    host.call("send", json!({"botId": lead, "text": "MANAGE create_bot {\"name\": \"Stopped\"}"})).await;
    let stopped = wait(&host, &lead, card("Create bot Stopped")).await;
    host.call("stop", json!({"botId": lead})).await;
    wait(&host, &lead, |e| e["id"] == stopped["id"] && e["data"]["status"] == "cancelled").await;
    wait(&host, &lead, |e| {
        e["kind"] == "agent" && e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Refused: "))
    })
    .await;

    // The agent cancels the call (its tool timeout): the card expires and the bot works on.
    host.call("send", json!({"botId": lead, "text": "BLOCK"})).await;
    let workspace = host.home.join("bots").join(&lead).join("workspace");
    let servers: Value =
        serde_json::from_str(&std::fs::read_to_string(workspace.join("servers.json")).unwrap()).unwrap();
    let manage = servers.as_array().unwrap().iter().find(|s| s["name"] == "manage").unwrap();
    let args: Vec<&str> = manage["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    // Started the way the agent would, with the server's own env: it carries the host's data directory.
    let env =
        manage["env"].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap(), e["value"].as_str().unwrap()));
    let mut mcp = std::process::Command::new(manage["command"].as_str().unwrap())
        .args(args)
        .env_remove("CODYNC_HOME")
        .envs(env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    let mut send = |msg: Value| std::io::Write::write_all(&mut stdin, format!("{msg}\n").as_bytes()).unwrap();
    send(json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": "create_bot", "arguments": {"name": "Abandoned"}}}));
    let abandoned = wait(&host, &lead, card("Create bot Abandoned")).await;
    send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 7}}));
    wait(&host, &lead, |e| e["id"] == abandoned["id"] && e["data"]["status"] == "expired").await;
    let sync = host.snapshot().await;
    assert_eq!(sync["bots"].as_array().unwrap().iter().find(|b| b["id"] == lead).unwrap()["status"], "working");
    assert!(!named(&sync, "Stopped") && !named(&sync, "Abandoned"), "nothing was created");
    std::fs::write(workspace.join("release"), "").unwrap();
    drop(stdin);
    mcp.wait().unwrap();
}
