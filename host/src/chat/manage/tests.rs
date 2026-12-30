use super::*;
use crate::remote::identity::Identity;
use crate::store::Store;

fn hub(dir: &std::path::Path) -> Arc<Hub> {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    for (id, manage) in [("lead", true), ("dev", false)] {
        let cfg: BotConfig = serde_json::from_value(json!({"id": id, "name": id, "backend": "claude",
            "cwd": dir.to_string_lossy(), "manageTeam": manage, "connectors": ["github"], "skills": [],
            "mode": "bypassPermissions"}))
        .unwrap();
        store.save_bot(&cfg).unwrap();
    }
    let hub = Hub::new(store, "manage-test".into(), Identity::load_or_create(dir).unwrap(), "test".into(), 0);
    hub.start().unwrap();
    hub
}

fn notices(hub: &Hub, bot: &str) -> Vec<Value> {
    hub.store.history(bot, i64::MAX, 20).unwrap().into_iter().map(|e| e.data["text"].clone()).collect()
}

#[tokio::test]
async fn a_manager_creates_and_changes_bots_that_record_who_made_them() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    hub.update_bot(&json!({"id": "lead", "harnessMcp": false})).unwrap();
    let team = call(&hub, "lead", "list_team", &json!({})).await.unwrap();
    let team: Vec<_> = team["bots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["id"].clone(), b["you"].clone(), b["manageTeam"].clone()))
        .collect();
    assert_eq!(team.len(), 2);
    assert!(team.contains(&(json!("lead"), json!(true), json!(true))));
    assert!(team.contains(&(json!("dev"), json!(false), json!(false))));

    let routine =
        json!({"name": "Scan", "instruction": "Scan the repo", "triggers": [{"type": "interval", "seconds": 1800}]});
    let args = json!({"name": " Security Analyst ", "instructions": "Reviews code.", "agent": "claude",
        "avatarColor": "red", "routines": [routine]});
    let made = call(&hub, "lead", "create_bot", &args).await.unwrap();
    let id = made["bot"]["id"].as_str().unwrap();
    let cfg = hub.store.bot(id).unwrap().unwrap().config;
    assert_eq!(
        (cfg.name.as_str(), cfg.description.as_str(), cfg.avatar_color.as_str()),
        ("Security Analyst", "Reviews code.", "red")
    );
    // It manages the team like the bot that made it, and asks no less.
    assert_eq!((cfg.created_by.as_deref(), cfg.manage_team), (Some("lead"), true));
    assert_eq!(cfg.mode.as_deref(), Some("bypassPermissions"), "in the same mode");
    // Another agent may not have that mode: no bot is made on it.
    let other = json!({"name": "Reviewer", "agent": "codex"});
    let refused = call(&hub, "lead", "create_bot", &other).await.unwrap_err().to_string();
    assert!(refused.contains("bypassPermissions mode, which Codex may not have"), "{refused}");
    // And reaches only the connectors and skills it does, not every installed one.
    assert!(!cfg.harness_mcp);
    assert_eq!((cfg.connectors, cfg.skills), (vec!["github".to_owned()], vec![]));
    assert_eq!(made["routines"][0]["triggerDescriptions"][0], "Every 30 minutes");

    call(&hub, "lead", "update_bot", &json!({"botId": "dev", "instructions": "Writes code.", "hidden": true}))
        .await
        .unwrap();
    let dev = hub.store.bot("dev").unwrap().unwrap().config;
    assert_eq!((dev.description.as_str(), dev.hidden), ("Writes code.", true));
    // A manager changes its own setup too.
    call(&hub, "lead", "update_bot", &json!({"botId": "lead", "name": "Boss", "model": "opus"})).await.unwrap();
    let lead = hub.store.bot("lead").unwrap().unwrap().config;
    assert_eq!((lead.name.as_str(), lead.model.as_deref(), lead.auto_name), ("Boss", Some("opus"), false));
    assert_eq!(
        notices(&hub, "lead"),
        [
            json!("Created bot Security Analyst"),
            json!("Updated dev: Hidden, Instructions"),
            json!("Updated lead: Name, Model")
        ]
    );

    // The line of the bot it made says which one, so the apps open its chat from there; a changed bot's doesn't.
    let lines = hub.store.history("lead", i64::MAX, 20).unwrap();
    let made_ids: Vec<_> = lines.iter().map(|e| e.data["createdBotId"].as_str()).collect();
    assert_eq!(made_ids, [Some(id), None, None]);

    // Who made a bot is the host's record: a client's save can't rewrite it.
    hub.update_bot(&json!({"id": id, "createdBy": "dev"})).unwrap();
    assert_eq!(hub.store.bot(id).unwrap().unwrap().config.created_by.as_deref(), Some("lead"));

    let refused = |bot: &'static str, name: &'static str, args: Value| {
        let hub = hub.clone();
        async move { call(&hub, bot, name, &args).await.unwrap_err().to_string() }
    };
    assert!(refused("dev", "create_bot", json!({"name": "x"})).await.contains("may not manage the team"));
    assert!(refused("lead", "create_bot", json!({"name": "x", "avatarColor": "plaid"})).await.contains("avatarColor"));
    assert!(refused("lead", "create_bot", json!({"name": "x", "folder": "projects/x"})).await.contains("absolute"));
    let no_trigger = json!({"name": "x", "routines": [{"name": "r", "instruction": "i", "triggers": []}]});
    assert!(refused("lead", "create_bot", no_trigger).await.contains("triggers"));
    // Routines are checked as `save_routine` checks them, for the bot they're for.
    let lead_routine = hub.routines.save(&hub, "lead", &routine).unwrap()["routine"]["id"].clone();
    let other = json!({"botId": "dev", "routines": [{"id": lead_routine, "name": "r", "instruction": "i",
        "triggers": [{"type": "interval", "seconds": 1800}]}]});
    assert!(refused("lead", "update_bot", other).await.contains("routine not found"));
    let no_time = json!({"botId": "dev", "routines": [{"name": "r", "instruction": "i", "timeoutSeconds": 0,
        "triggers": [{"type": "interval", "seconds": 1800}]}]});
    assert!(refused("lead", "update_bot", no_time).await.contains("timeoutSeconds"));
    // A manager's own fallbacks are the user's once they turned that off, also through update_bot.
    hub.update_bot(&json!({"id": "lead", "selfFallbacks": false})).unwrap();
    let own = json!({"botId": "lead", "fallbacks": [{"agent": "codex"}]});
    assert!(refused("lead", "update_bot", own).await.contains("turned off setting your own fallbacks"));
    // A change too long for its card to show in full never reaches the card: under a network rule's ceiling,
    // which asks whatever the bot's mode, and in a mode that asks.
    let long = json!({"name": "x", "agent": "claude", "instructions": "a".repeat(MAX_INSTRUCTIONS_CHARS)});
    let lead = hub.store.bot("lead").unwrap().unwrap().config;
    assert!(hub.ceilings.approves_by_itself(&lead));
    hub.ceilings.set("lead", codync_network::Access::Auto);
    assert!(!hub.ceilings.approves_by_itself(&lead));
    assert!(refused("lead", "create_bot", long.clone()).await.contains("too long for its approval card"));
    hub.ceilings.set("lead", codync_network::Access::Allow);
    hub.update_bot(&json!({"id": "lead", "mode": "plan"})).unwrap();
    assert!(refused("lead", "create_bot", long).await.contains("too long for its approval card"));
    assert_eq!(hub.store.bots().unwrap().len(), 3, "a refused change creates nothing");
    assert_eq!(hub.routines.list("dev")["routines"], json!([]));
    // A manager's bots stop at its createdBots limit, once the user turns that on (off by default).
    hub.update_bot(&json!({"id": "lead", "limits": {"createdBots": {"on": true, "at": 20}}})).unwrap();
    let made = |b: &crate::store::BotRow| b.config.created_by.as_deref() == Some("lead");
    let before = hub.store.bots().unwrap().iter().filter(|b| made(b)).count();
    for n in before..20 {
        let cfg: BotConfig =
            serde_json::from_value(json!({"id": format!("made{n}"), "name": "made", "backend": "claude",
            "cwd": dir.to_string_lossy(), "createdBy": "lead"}))
            .unwrap();
        hub.store.save_bot(&cfg).unwrap();
    }
    assert!(refused("lead", "create_bot", json!({"name": "x"})).await.contains("already created under you"));
    // Nor can a bot it made add one past it: the limit bounds the whole tree under the manager.
    let child = hub.store.bot(id).unwrap().unwrap().config;
    assert!(check_created(&hub.store, &child).unwrap_err().to_string().contains("already created under Boss"));
    // A change's routines stop at its createdRoutines limit, once the user turns that on (off by default).
    let six = json!({"routines": vec![routine.clone(); 6]});
    let lead = hub.store.bot("lead").unwrap().unwrap().config;
    assert_eq!(routines(&hub, "dev", &six, &lead).unwrap().0.len(), 6, "off: no cap");
    hub.update_bot(&json!({"id": "lead", "limits": {"createdRoutines": {"on": true, "at": 5}}})).unwrap();
    let lead = hub.store.bot("lead").unwrap().unwrap().config;
    let capped = routines(&hub, "dev", &six, &lead).unwrap_err().to_string();
    assert!(capped.contains("at most 5 routines at once"), "{capped}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_card_lists_the_routines_before_the_instructions() {
    let fields = setup_patch(&json!({"name": "Scout", "instructions": "Watches the repo."}), &[]).unwrap();
    assert_eq!(
        describe(
            &Store::open(std::path::Path::new(":memory:")).unwrap(),
            &fields,
            &["• Scan (Every 30 minutes): Scan it".into()]
        ),
        "Name: Scout\nRoutines:\n• Scan (Every 30 minutes): Scan it\nInstructions:\nWatches the repo."
    );
}

/// #395: a manager sets a bot's model settings (effort…) the way it sets its model; a card shows them. Checking a
/// value against the agent's model list (`acp::models::check_options`) starts the agent, so the calls here set them empty
/// and the model they'd be checked against is picked by `model_after`.
#[test]
fn a_card_words_a_mode_as_the_settings_do() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let said = |mode: Value| describe(&store, &Map::from_iter([("mode".to_owned(), mode)]), &[]);
    assert_eq!(said(json!("auto")), "Mode: Auto");
    assert_eq!(said(json!("ask")), "Mode: Ask me");
    assert_eq!(said(json!("approveAll")), "Mode: Approve automatically");
    assert_eq!(said(json!("acceptEdits")), "Mode: acceptEdits", "an agent's own keeps its id");
    assert_eq!(said(Value::Null), "Mode: Default");
}

#[tokio::test]
async fn a_manager_sets_a_bots_reasoning_effort() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    hub.update_bot(&json!({"id": "dev", "modelOptions": {"effort": "low"}})).unwrap();
    call(&hub, "lead", "update_bot", &json!({"botId": "dev", "modelOptions": {}})).await.unwrap();
    assert!(hub.store.bot("dev").unwrap().unwrap().config.model_options.is_empty(), "back to the model's defaults");
    let number = json!({"botId": "dev", "modelOptions": {"effort": 1}});
    let refused = call(&hub, "lead", "update_bot", &number).await.unwrap_err().to_string();
    assert!(refused.contains("modelOptions must map"), "{refused}");
    let fields =
        setup_patch(&json!({"model": "opus", "modelOptions": {"effort": "high", "fast": "true"}}), &[]).unwrap();
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    assert_eq!(describe(&store, &fields, &[]), "Model: opus\nModel settings: effort high, fast true");
    assert_eq!(model_after(&fields, Some("sonnet")), Some("opus"), "checked against the new model");
    let options_only = setup_patch(&json!({"modelOptions": {"effort": "high"}}), &[]).unwrap();
    assert_eq!(model_after(&options_only, Some("sonnet")), Some("sonnet"), "against the bot's own");
    let default = setup_patch(&json!({"model": "", "modelOptions": {"effort": "high"}}), &[]).unwrap();
    assert_eq!(model_after(&default, Some("sonnet")), None, "against the agent's default");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_thread_manages_the_team_as_its_bot() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let lead = agent_bot(&hub, "lead").unwrap();
    let thread = BotConfig { id: "thread-1".into(), thread_of: Some("lead".into()), ..lead };
    hub.store.save_bot(&thread).unwrap();

    let team = call(&hub, "thread-1", "list_team", &json!({})).await.unwrap();
    let ids: Vec<_> = team["bots"].as_array().unwrap().iter().map(|b| (b["id"].clone(), b["you"].clone())).collect();
    assert_eq!(ids.len(), 2, "no thread in the team: {ids:?}");
    assert!(ids.contains(&(json!("lead"), json!(true))), "the thread is its bot");
    assert!(call(&hub, "thread-1", "update_bot", &json!({"botId": "thread-1", "name": "x"})).await.is_err());

    let made = call(&hub, "thread-1", "create_bot", &json!({"name": "Scout", "agent": "claude"})).await.unwrap();
    assert_eq!(made["bot"]["createdBy"], "lead", "what a thread creates is its bot's");
    assert!(notices(&hub, "thread-1").contains(&json!("Created bot Scout")), "the notice is the thread's turn's");

    // Its bot's switches reach its threads: it loses Manage the team, and so does the thread.
    hub.update_bot(&json!({"id": "lead", "manageTeam": false, "computer": true})).unwrap();
    let thread = hub.store.bot("thread-1").unwrap().unwrap().config;
    assert_eq!((thread.manage_team, thread.computer), (false, true));
    assert!(call(&hub, "thread-1", "list_team", &json!({})).await.is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn the_team_lock_refuses_a_change_whose_card_went_stale_and_names_who_changed_it() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let dev = agent_bot(&hub, "dev").unwrap();
    let seen = writes::Seen::of(&hub, &dev);
    let roster = writes::roster(&hub.store).unwrap();
    {
        let writing = hub.team_writes.lock();
        assert!(writing.check(&hub, &dev, "dev", &seen, "dev").is_ok(), "nothing changed");
    }

    // A manager's change lands while the card waits: the later writer is told who made it.
    let renamed = call(&hub, "lead", "update_bot", &json!({"botId": "dev", "name": "Reviewer"})).await.unwrap();
    assert_eq!(renamed["bot"]["name"], "Reviewer");
    let now = agent_bot(&hub, "dev").unwrap();
    let writing = hub.team_writes.lock();
    let stale = writing.check(&hub, &now, "dev", &seen, "dev").unwrap_err();
    assert!(stale.to_string().starts_with("lead changed dev while your approval card waited"), "{stale}");
    assert_eq!(stale.downcast_ref::<Refused>().map(|r| r.category), Some("stale"));
    assert!(writing.check_fields(&now, "dev", &seen, "dev").is_err(), "and under the save's lock");
    assert!(writing.check(&hub, &now, "dev", &seen, "lead").is_ok(), "nor its own change to the same bot");
    assert!(writing.check_fields(&now, "dev", &seen, "lead").is_ok());
    let now_roster = writes::roster(&hub.store).unwrap();
    let created = writing.check_roster(&now_roster, &roster, "dev").unwrap_err();
    assert!(created.to_string().starts_with("lead changed the team"), "{created}");
    assert!(writing.check_roster(&now_roster, &roster, "lead").is_ok(), "a manager's own changes aren't stale to it");
    drop(writing);
    // A check that fails inside the save's lock writes nothing.
    let refused = hub.update_bot_if(&json!({"id": "dev", "name": "Other"}), |_| anyhow::bail!("stale"));
    assert!(refused.is_err());
    assert_eq!(agent_bot(&hub, "dev").unwrap().name, "Reviewer");

    // One no manager made (the user's, in a client) is the user's or another bot's.
    hub.update_bot(&json!({"id": "dev", "description": "Reviews"})).unwrap();
    let after = writes::Seen::of(&hub, &agent_bot(&hub, "dev").unwrap());
    let writing = hub.team_writes.lock();
    let stale =
        writing.check(&hub, &agent_bot(&hub, "dev").unwrap(), "Reviewer", &writes::Seen::of(&hub, &now), "lead");
    assert!(stale.unwrap_err().to_string().starts_with("The user or another bot changed Reviewer"));
    assert!(writing.check(&hub, &agent_bot(&hub, "dev").unwrap(), "Reviewer", &after, "lead").is_ok());
    drop(writing);

    // The host naming a bot itself leaves no manager's card stale.
    let roster = writes::roster(&hub.store).unwrap();
    hub.team_writes.host_update(&hub, &json!({"id": "dev", "name": "Named"})).unwrap();
    let writing = hub.team_writes.lock();
    assert!(writing.check_roster(&writes::roster(&hub.store).unwrap(), &roster, "lead").is_ok());
    assert!(writing.check(&hub, &agent_bot(&hub, "dev").unwrap(), "Named", &after, "lead").is_ok());
    drop(writing);

    // But an exempt change made after someone else's doesn't hide theirs: the card is stale to the user's edit.
    let card = writes::Seen::of(&hub, &agent_bot(&hub, "dev").unwrap());
    let roster = writes::roster(&hub.store).unwrap();
    hub.update_bot(&json!({"id": "dev", "description": "Edited", "name": "Mine"})).unwrap();
    hub.team_writes.host_update(&hub, &json!({"id": "dev", "name": "Named again"})).unwrap();
    let now = agent_bot(&hub, "dev").unwrap();
    let writing = hub.team_writes.lock();
    let stale = writing.check(&hub, &now, "Named", &card, "lead").unwrap_err();
    assert!(stale.to_string().starts_with("The user or another bot changed Named"), "{stale}");
    assert!(writing.check_fields(&now, "Named", &card, "lead").is_err());
    assert!(writing.check_roster(&writes::roster(&hub.store).unwrap(), &roster, "lead").is_err());
    drop(writing);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A host cut off after making a bot but before noting it finds that bot by the id its card's payload holds.
#[tokio::test]
async fn a_create_cut_off_after_the_save_finds_the_bot_it_made() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let id = uuid::Uuid::new_v4().to_string();
    let cfg: BotConfig = serde_json::from_value(json!({"id": id, "name": "Analyst", "backend": "claude",
        "cwd": dir.to_string_lossy(), "connectors": [], "skills": []}))
    .unwrap();
    let payload = json!({"cfg": cfg, "seen": writes::roster(&hub.store).unwrap(), "routines": [], "bot": "lead",
        "caller": "lead", "handedOn": handed_on(&agent_bot(&hub, "lead").unwrap())});
    assert!(check_create(&hub, &payload).is_none(), "nothing made yet");
    execute_create(&hub, &payload).await.unwrap();
    let found = check_create(&hub, &payload).expect("found").unwrap();
    assert_eq!(found["bot"]["id"], json!(id));
    assert!(execute_create(&hub, &payload).await.is_err(), "never made twice");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The user changes the manager's settings while its card waits, then allows the card: what it may do now counts.
#[tokio::test]
async fn an_allowed_change_keeps_to_what_the_manager_may_do_by_then() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let lead = agent_bot(&hub, "lead").unwrap();
    let create = |name: &str| {
        let id = uuid::Uuid::new_v4().to_string();
        let cfg = BotConfig { id, name: name.into(), created_by: Some("lead".into()), ..lead.clone() };
        json!({"cfg": cfg, "seen": writes::roster(&hub.store).unwrap(), "routines": [], "bot": "lead",
            "caller": "lead", "handedOn": handed_on(&lead)})
    };
    let category = |e: anyhow::Error| crate::analytics::category(&e);

    for (key, value) in [
        ("connectors", json!([])),
        ("skills", json!(["review"])),
        ("mode", json!("plan")),
        ("harnessMcp", json!(!lead.harness_mcp)),
    ] {
        hub.update_bot(&json!({"id": "lead", key: value})).unwrap();
        let refused = execute_create(&hub, &create("scout")).await.unwrap_err();
        let said = format!("{refused:#}");
        assert_eq!(category(refused), "stale", "{key}: {said}");
        hub.update_bot(&json!({"id": "lead", "connectors": lead.connectors, "skills": lead.skills, "mode": lead.mode, "harnessMcp": lead.harness_mcp}))
            .unwrap();
    }
    execute_create(&hub, &create("scout")).await.expect("nothing it hands on changed");

    let (dev, asked) = (agent_bot(&hub, "dev").unwrap(), create("late"));
    let rename = json!({"id": "dev", "name": "dev", "fields": {"name": "Renamed"}, "routines": [],
        "seen": writes::Seen::of(&hub, &dev), "bot": "lead", "caller": "lead"});
    hub.update_bot(&json!({"id": "lead", "manageTeam": false})).unwrap();
    assert_eq!(category(execute_create(&hub, &asked).await.unwrap_err()), "not_allowed");
    assert_eq!(category(execute_update(&hub, &rename).await.unwrap_err()), "not_allowed");
    assert_eq!(agent_bot(&hub, "dev").unwrap().name, "dev");
    assert!(hub.store.bots().unwrap().iter().all(|b| b.config.name != "late"), "no bot was made");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A refused team change names why in `team_managed`'s `error`, not `other`.
#[tokio::test]
async fn a_refused_team_change_names_why() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let category = |e: anyhow::Error| crate::analytics::category(&e);
    let off = call(&hub, "dev", "list_team", &json!({})).await.unwrap_err();
    assert_eq!(category(off), "not_allowed");
    let nameless = call(&hub, "lead", "create_bot", &json!({"instructions": "x"})).await.unwrap_err();
    assert_eq!(category(nameless), "input");
    let unknown = call(&hub, "lead", "update_bot", &json!({"botId": "nobody", "name": "x"})).await.unwrap_err();
    assert_eq!(category(unknown), "unknown_bot");
    let nothing = call(&hub, "lead", "update_bot", &json!({"botId": "dev"})).await.unwrap_err();
    assert_eq!(category(nothing), "input");
    let other = call(&hub, "lead", "create_bot", &json!({"name": "Reviewer", "agent": "codex"})).await.unwrap_err();
    assert_eq!(category(other), "mode");
}
