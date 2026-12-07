use super::*;
use crate::agent::bot::Cmd;
use crate::remote::identity::Identity;
use crate::store::Store;
use std::time::Duration;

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
            json!("Updated dev: hidden, instructions"),
            json!("Updated lead: name, model")
        ]
    );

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

async fn mock_icon_cloud() -> String {
    let router = axum::Router::new().route(
        "/v1/host/icons/{slot}",
        axum::routing::put(|| async { axum::http::StatusCode::OK }).delete(|| async { axum::http::StatusCode::OK }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    url
}

#[tokio::test]
async fn create_and_update_bot_support_avatar_image_validation_persistence_and_clear() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let cloud_url = mock_icon_cloud().await;
    hub.store.kv_set("test_cloud_url", &cloud_url).unwrap();

    assert!(arguments().contains("avatarImage"));

    let svg_red = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#ff0000"/></svg>"##;
    let svg_blue = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#0000ff"/></svg>"##;
    let red_data_url = format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg_red));
    let blue_raw_b64 = STANDARD.encode(svg_blue);

    // Pre-validation rejects invalid formats and oversized payloads before creating any bot.
    let bots_before = hub.store.bots().unwrap().len();
    let big_svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"32\" height=\"32\"><!--{}--></svg>",
        "a".repeat(257 * 1024)
    );
    for (label, bad_avatar) in [
        ("non-image bytes", json!(format!("data:image/png;base64,{}", STANDARD.encode(b"not an image")))),
        ("wrong mime", json!(format!("data:text/plain;base64,{}", STANDARD.encode(svg_red)))),
        ("non-base64 data url", json!("data:image/svg+xml,<svg/>")),
        ("invalid base64", json!("not!valid!base64")),
        ("oversized svg", json!(format!("data:image/svg+xml;base64,{}", STANDARD.encode(big_svg.as_bytes())))),
        ("non-string", json!(123)),
    ] {
        let err =
            call(&hub, "lead", "create_bot", &json!({"name": "BadBot", "avatarImage": bad_avatar})).await.unwrap_err();
        assert_eq!(err.downcast_ref::<Refused>().map(|r| r.category), Some("avatar"), "{label}: {err}");
    }
    assert_eq!(hub.store.bots().unwrap().len(), bots_before, "rejected avatarImage creates no bot");

    // create_bot with valid data URL saves normalized icon under bot:<id>.
    let mut png_bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(4, 4).write_to(&mut png_bytes, image::ImageFormat::Png).unwrap();
    let png_data_url = format!("data:image/png;base64,{}", STANDARD.encode(png_bytes.into_inner()));
    let mut card_fields = setup_patch(&json!({"name": "CardBot"}), &[]).unwrap();
    card_fields.insert("avatarImage".into(), "custom image".into());
    let card_text = describe(&hub.store, &card_fields, &[]);
    assert!(card_text.contains("Avatar image: custom image"), "{card_text}");

    let made =
        call(&hub, "lead", "create_bot", &json!({"name": "IconBot", "agent": "claude", "avatarImage": red_data_url}))
            .await
            .unwrap();
    let id = made["bot"]["id"].as_str().unwrap().to_owned();
    let key = format!("bot:{id}");
    let first_url = crate::icons::snapshot(&hub.store).unwrap().icons.get(&key).expect("icon saved").data_url.clone();
    assert!(first_url.starts_with("data:image/png;base64,"));

    // update_bot with PNG data URL and raw base64 SVG both update the icon cleanly.
    call(&hub, "lead", "update_bot", &json!({"botId": id, "avatarImage": png_data_url})).await.unwrap();
    let png_url = crate::icons::snapshot(&hub.store).unwrap().icons.get(&key).expect("png icon saved").data_url.clone();
    assert!(png_url.starts_with("data:image/png;base64,"));
    assert_ne!(png_url, first_url);

    // update_bot with raw base64 updates the icon even when no BotConfig fields change.
    call(&hub, "lead", "update_bot", &json!({"botId": id, "avatarImage": blue_raw_b64})).await.unwrap();
    let second_url =
        crate::icons::snapshot(&hub.store).unwrap().icons.get(&key).expect("icon updated").data_url.clone();
    assert!(second_url.starts_with("data:image/png;base64,"));
    assert_ne!(second_url, first_url);

    // A rejected combined patch must not change the icon: settings are checked before icons::set. The fixture
    // "lead" has no lead flag; make it the real lead so `hidden: true` fails config validation.
    hub.make_lead("lead").unwrap();
    let err = call(&hub, "lead", "update_bot", &json!({"botId": "lead", "hidden": true, "avatarImage": red_data_url}))
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("lead bot can't be hidden"), "{err:#}");
    let lead_icon = crate::icons::snapshot(&hub.store).unwrap().icons.get("bot:lead").cloned();
    assert_eq!(lead_icon.map(|i| i.data_url), None, "a failed update left the lead bot's avatar untouched");

    // update_bot with empty string removes custom icon.
    call(&hub, "lead", "update_bot", &json!({"botId": id, "avatarImage": ""})).await.unwrap();
    assert!(!crate::icons::snapshot(&hub.store).unwrap().icons.contains_key(&key));

    assert_eq!(
        notices(&hub, "lead"),
        [
            json!("Created bot IconBot"),
            json!("Updated IconBot: avatar image"),
            json!("Updated IconBot: avatar image"),
            json!("Updated IconBot: avatar image"),
        ]
    );

    // If icons::set fails after create_bot (e.g. cloud off), the newly created bot is rolled back cleanly.
    hub.store.kv_set("test_cloud_url", "").unwrap();
    let live_before: Vec<String> =
        hub.store.bots().unwrap().into_iter().filter(|b| !b.deleted).map(|b| b.config.id).collect();
    let err = call(
        &hub,
        "lead",
        "create_bot",
        &json!({"name": "RollbackBot", "agent": "claude", "avatarImage": red_data_url}),
    )
    .await
    .unwrap_err();
    assert!(format!("{err:#}").contains("rolled back"), "{err:#}");
    let live_after: Vec<String> =
        hub.store.bots().unwrap().into_iter().filter(|b| !b.deleted).map(|b| b.config.id).collect();
    assert_eq!(live_after, live_before, "bot was rolled back on icon save failure");

    std::fs::remove_dir_all(&dir).unwrap();
}

/// The upload handler holds the call open until the test has made a genuinely later write.
#[tokio::test]
async fn rollback_keeps_settings_written_after_the_failed_patch() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    hub.update_bot(&json!({"id": "dev", "model": "sonnet", "modelOptions": {"effort": "low"},
        "autoName": true, "hidden": true}))
        .unwrap();
    let before = hub.store.bot("dev").unwrap().unwrap().config;
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let router = axum::Router::new().route(
        "/v1/host/icons/{slot}",
        axum::routing::put({
            let entered = entered.clone();
            let release = release.clone();
            move || {
                let entered = entered.clone();
                let release = release.clone();
                async move {
                    entered.notify_one();
                    release.notified().await;
                    axum::http::StatusCode::SERVICE_UNAVAILABLE
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    hub.store.kv_set("test_cloud_url", &format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut events = hub.events.subscribe();
    let mut commands = hub.attach_bot_for_test("dev");
    let notices_before = notices(&hub, "lead");
    let pending = tokio::spawn({
        let hub = hub.clone();
        async move {
            let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#;
            call(
                &hub,
                "lead",
                "update_bot",
                &json!({"botId": "dev", "name": "Temporary name",
                "model": "opus", "instructions": "Partially saved", "hidden": false,
                "avatarImage": STANDARD.encode(svg)}),
            )
            .await
        }
    });
    tokio::time::timeout(Duration::from_secs(5), entered.notified()).await.expect("upload reached the handler");
    // This assertion fixes the ordering: the manager's settings already landed and the upload is still blocked.
    let applied = hub.store.bot("dev").unwrap().unwrap().config;
    assert_eq!(applied.description, "Partially saved");
    assert_eq!(applied.model.as_deref(), Some("opus"));
    assert!(applied.model_options.is_empty());
    assert!(!applied.auto_name && !applied.hidden);
    assert!(!pending.is_finished());
    hub.update_bot(&json!({"id": "dev", "description": "A later edit", "avatarColor": "red"})).unwrap();
    hub.make_lead("dev").unwrap();
    release.notify_one();
    let err = tokio::time::timeout(Duration::from_secs(5), pending).await.unwrap().unwrap().unwrap_err();
    assert!(format!("{err:#}").contains("settings were rolled back"), "{err:#}");
    let after = hub.store.bot("dev").unwrap().unwrap().config;
    assert_eq!(after.description, "A later edit", "a later write to the same field survives");
    assert_eq!(after.avatar_color, "red", "a later write to an unrelated field survives");
    assert!(after.lead && !after.hidden, "rollback must not re-hide the new lead");
    assert_eq!(after.name, before.name);
    assert_eq!(after.auto_name, before.auto_name, "rename's dependent field is restored");
    assert_eq!(after.model, before.model);
    assert_eq!(after.model_options, before.model_options, "model's dependent options are restored");
    crate::hub::validate(&after).unwrap();
    assert_eq!(notices(&hub, "lead"), notices_before);
    let mut last_cmd = None;
    while let Ok(cmd) = commands.try_recv() {
        if let Cmd::Reconfigure(cfg) = cmd {
            last_cmd = Some(*cfg);
        }
    }
    assert_eq!(serde_json::to_value(last_cmd.unwrap()).unwrap(), serde_json::to_value(&after).unwrap());
    let mut last_event = None;
    while let Ok(event) = events.try_recv() {
        if event["type"] == "bot" && event["bot"]["id"] == "dev" {
            last_event = Some(event["bot"].clone());
        }
    }
    let last_event = last_event.expect("independent bot event channel received the restored config");
    assert_eq!(last_event["description"], "A later edit");
    assert_eq!(last_event["modelOptions"], json!({"effort": "low"}));
    assert_eq!(last_event["hidden"], false);
    server.abort();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An image that can't be saved must roll back settings saved earlier in the same `update_bot` call.
#[tokio::test]
async fn update_bot_rolls_back_settings_when_the_avatar_cannot_be_saved() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let cloud_url = mock_icon_cloud().await;
    hub.store.kv_set("test_cloud_url", &cloud_url).unwrap();

    let mut png_bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(4, 4).write_to(&mut png_bytes, image::ImageFormat::Png).unwrap();
    let data_url = format!("data:image/png;base64,{}", STANDARD.encode(png_bytes.into_inner()));
    call(&hub, "lead", "update_bot", &json!({"botId": "dev", "avatarImage": data_url.clone()})).await.unwrap();
    let icon_key = "bot:dev";
    assert!(crate::icons::snapshot(&hub.store).unwrap().icons.contains_key(icon_key), "first icon saved");
    let saved_url = crate::icons::snapshot(&hub.store).unwrap().icons.get(icon_key).unwrap().data_url.clone();

    let before = hub.store.bot("dev").unwrap().unwrap().config;
    let notices_before = notices(&hub, "lead");
    let mut events = hub.events.subscribe();
    let mut commands = hub.attach_bot_for_test("dev");
    // Cloud storage refuses the second write: the setting was saved first, then rolled back with every hub effect.
    hub.store.kv_set("test_cloud_url", "").unwrap();
    let err = call(
        &hub,
        "lead",
        "update_bot",
        &json!({"botId": "dev", "instructions": "Partially saved", "avatarImage": data_url}),
    )
    .await
    .unwrap_err();
    assert!(format!("{err:#}").contains("settings were rolled back"), "{err:#}");
    let after = hub.store.bot("dev").unwrap().unwrap().config;
    assert_eq!(after.description, before.description, "settings rolled back on icon save failure");
    assert_eq!(notices(&hub, "lead"), notices_before, "a failed call sends no change notice");
    let mut saw_new = false;
    let mut last_cmd = None;
    while let Ok(cmd) = commands.try_recv() {
        if let Cmd::Reconfigure(cfg) = cmd {
            saw_new |= cfg.description == "Partially saved";
            last_cmd = Some(cfg.description);
        }
    }
    assert!(saw_new, "the actor first received the failed patch");
    assert_eq!(last_cmd.as_deref(), Some(before.description.as_str()), "the actor's last config is restored");
    let mut saw_new = false;
    let mut saw_restored = false;
    let mut last_event = None;
    while let Ok(event) = events.try_recv() {
        if event["type"] == "bot" {
            saw_new |= event["bot"]["description"] == "Partially saved";
            saw_restored |= event["bot"]["description"] == before.description;
            last_event = Some(event["bot"]["description"].as_str().unwrap_or_default().to_owned());
        }
    }
    assert!(saw_new && saw_restored, "clients saw both the new and the restored config event");
    assert_eq!(last_event.as_deref(), Some(before.description.as_str()), "the clients' last event is restored");
    assert_eq!(
        crate::icons::snapshot(&hub.store).unwrap().icons.get(icon_key).map(|i| i.data_url.clone()),
        Some(saved_url),
        "the previous icon is intact"
    );

    std::fs::remove_dir_all(&dir).unwrap();
}
