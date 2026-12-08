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
    // A group a manager created doesn't use up the budget: making bots, not rooms, is what multiplies.
    let crew: BotConfig = serde_json::from_value(json!({"id": "crew", "name": "Crew", "kind": "group",
        "members": ["lead"], "createdBy": "lead"}))
    .unwrap();
    hub.store.save_bot(&crew).unwrap();
    hub.update_bot(&json!({"id": "lead", "limits": {"createdBots": {"on": true, "at": 20}}})).unwrap();
    let made = |b: &crate::store::BotRow| !b.config.is_group() && b.config.created_by.as_deref() == Some("lead");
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

#[tokio::test]
async fn a_manager_lists_creates_and_changes_local_groups() {
    let dir = std::env::temp_dir().join(format!("codync-manage-{}-groups", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let plain: BotConfig = serde_json::from_value(json!({"id": "plain", "name": "Plain", "plain": true,
        "hidden": true, "backend": "custom", "command": "unused"}))
    .unwrap();
    let nested: BotConfig = serde_json::from_value(json!({"id": "nested", "name": "Nested", "kind": "group",
        "members": ["dev"]}))
    .unwrap();
    let thread: BotConfig = serde_json::from_value(json!({"id": "thread-1", "name": "Thread", "backend": "claude",
        "cwd": dir.to_string_lossy(), "threadOf": "dev"}))
    .unwrap();
    let old: BotConfig = serde_json::from_value(json!({"id": "old", "name": "Old", "backend": "claude",
        "cwd": dir.to_string_lossy()}))
    .unwrap();
    for cfg in [plain, nested, thread, old] {
        hub.store.save_bot(&cfg).unwrap();
    }
    hub.store.delete_bot("old").unwrap();

    let groups = call(&hub, "lead", "list_groups", &json!({})).await.unwrap();
    assert_eq!(groups["groups"][0]["name"], "Nested");
    assert_eq!(groups["groups"][0]["members"][0]["name"], "dev", "metadata only, never a chat");

    let refused = |bot: &'static str, name: &'static str, args: Value| {
        let hub = hub.clone();
        async move { call(&hub, bot, name, &args).await.unwrap_err().to_string() }
    };
    assert!(refused("dev", "list_groups", json!({})).await.contains("may not manage the team"));
    assert!(
        refused("lead", "create_group", json!({"name": "G", "members": ["nested"]}))
            .await
            .contains("group can't be a member")
    );
    assert!(
        refused("lead", "create_group", json!({"name": "G", "members": ["plain"]}))
            .await
            .contains("unknown or unavailable")
    );
    assert!(
        refused("lead", "create_group", json!({"name": "G", "members": ["thread-1"]})).await.contains("not a thread")
    );
    assert!(
        refused("lead", "create_group", json!({"name": "G", "members": ["remote@mac"]}))
            .await
            .contains("unknown or unavailable")
    );
    assert!(
        refused("lead", "create_group", json!({"name": "G", "members": ["missing"]}))
            .await
            .contains("unknown or unavailable")
    );
    assert!(
        refused("lead", "create_group", json!({"name": "G", "members": ["old"]}))
            .await
            .contains("unknown or unavailable")
    );
    assert!(
        refused("lead", "create_group", json!({"name": "G", "members": ["lead", "lead"]}))
            .await
            .contains("same bot twice")
    );
    assert!(refused("lead", "create_group", json!({"name": "G", "members": []})).await.contains("at least one"));

    let made = call(&hub, "lead", "create_group", &json!({"name": "Crew", "topic": "Ship it", "members": ["lead"]}))
        .await
        .unwrap();
    let id = made["group"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["group"]["topic"], "Ship it");
    assert_eq!(made["group"]["members"][0]["name"], "lead");
    assert_eq!(hub.store.bot(&id).unwrap().unwrap().config.created_by.as_deref(), Some("lead"));

    // With no topic the group still builds: `description` must be left out, not sent as null.
    let plain =
        call(&hub, "lead", "create_group", &json!({"name": "Plain", "members": ["dev", "lead"]})).await.unwrap();
    assert_eq!(plain["group"]["topic"], "");
    // Same members reopen the existing group and report its real name, not the requested one.
    let reopened =
        call(&hub, "lead", "create_group", &json!({"name": "Again", "members": ["lead", "dev"]})).await.unwrap();
    assert_eq!(reopened["group"]["id"], plain["group"]["id"]);
    assert_eq!(reopened["group"]["name"], "Plain", "the real group name is returned");

    let changed = call(&hub, "lead", "update_group", &json!({"groupId": id, "name": "Squad", "addMembers": ["dev"]}))
        .await
        .unwrap();
    assert_eq!(changed["group"]["name"], "Squad", "a name change lands");
    assert_eq!(changed["group"]["members"][0]["id"], "lead");
    assert_eq!(changed["group"]["members"][1]["id"], "dev", "addMembers appends");
    let removed = call(&hub, "lead", "update_group", &json!({"groupId": id, "removeMembers": ["dev"]})).await.unwrap();
    assert_eq!(removed["group"]["members"].as_array().unwrap().len(), 1, "removeMembers takes one out");
    assert!(
        refused("lead", "update_group", json!({"groupId": id, "members": ["lead"]}))
            .await
            .contains("nothing to change")
    );
    assert!(
        refused("lead", "update_group", json!({"groupId": "unknown", "name": "X"})).await.contains("unknown group")
    );
    assert!(refused("lead", "update_group", json!({"groupId": "dev", "name": "X"})).await.contains("unknown group"));
    assert!(
        refused("lead", "update_group", json!({"groupId": id, "members": ["lead"], "addMembers": ["dev"]}))
            .await
            .contains("not both")
    );
    assert_eq!(
        notices(&hub, "lead"),
        [
            json!("Created group Crew"),
            json!("Created group Plain"),
            json!("Opened group Plain"),
            json!("Updated Crew: name, members"),
            json!("Updated Squad: members")
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A user edit to a group's members while the manager's card waits must win: the update writes back
/// only if the saved name, topic and members are still what the card described. `update_bot_if`
/// rechecks under the same `emit_lock` as the write, so no stale overwrite can slip in between.
#[tokio::test]
async fn a_group_changed_while_the_card_waits_is_not_overwritten() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-race-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made = call(&hub, "lead", "create_group", &json!({"name": "Crew", "members": ["dev"]})).await.unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();
    // Force a card under Auto: a ceiling holds the manager's turn to Ask, so the change waits.
    hub.ceilings.set("lead", codync_network::Access::Ask);

    let mut commands = hub.attach_bot_for_test("lead");
    let call_hub = hub.clone();
    let call_gid = gid.clone();
    let task = tokio::spawn(async move {
        call(&call_hub, "lead", "update_group", &json!({"groupId": call_gid, "addMembers": ["lead"]})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { title, reply, .. } = cmd {
            assert!(title.contains("Change group Crew"), "{title}");
            break reply;
        }
    };
    // While the card is up, the user edits the group: another bot joins it.
    hub.update_bot(&json!({"id": gid, "members": ["dev", "lead"]})).unwrap();
    reply.send(true).unwrap();

    let err = task.await.unwrap().unwrap_err().to_string();
    assert!(err.contains("the group changed while your card was up"), "{err}");
    let members = hub.store.bot(&gid).unwrap().unwrap().config.members;
    assert_eq!(members, ["dev".to_owned(), "lead".to_owned()], "the user's edit survives");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// In the group's own room the approval card marks the member `NeedsYou`, and that bumps the group's
/// rev without changing its saved setup. Allow still applies; only a real change to the saved group refuses.
#[tokio::test]
async fn an_approval_in_the_groups_room_still_applies() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-room-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made = call(&hub, "lead", "create_group", &json!({"name": "Crew", "members": ["dev"]})).await.unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();
    hub.ceilings.set("lead", codync_network::Access::Ask);
    // The manager's turn is in this group's room, so NeedsYou touches the group as well as the member.
    hub.set_runtime("lead", |r| {
        r.status = crate::hub::BotStatus::Working;
        r.lane = Some(Lane::main(&gid));
    });
    let rev_before = hub.store.bot(&gid).unwrap().unwrap().rev;

    let mut commands = hub.attach_bot_for_test("lead");
    let call_hub = hub.clone();
    let call_gid = gid.clone();
    let task = tokio::spawn(async move {
        call(&call_hub, "lead", "update_group", &json!({"groupId": call_gid, "name": "Squad"})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { title, reply, .. } = cmd {
            assert!(title.contains("Change group Crew"), "{title}");
            break reply;
        }
    };
    hub.set_runtime("lead", |r| r.status = crate::hub::BotStatus::NeedsYou);
    let rev_after = hub.store.bot(&gid).unwrap().unwrap().rev;
    assert!(rev_after > rev_before, "the room's card bumps the group's rev");
    reply.send(true).unwrap();

    let updated = task.await.unwrap().unwrap();
    assert_eq!(updated["group"]["name"], "Squad", "Allow applies when only rev moved");
    assert_eq!(hub.store.bot(&gid).unwrap().unwrap().config.members, ["dev".to_owned()]);
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Same members reopen the existing group. The card must describe that group, not the requested name and topic.
#[tokio::test]
async fn reopening_a_group_asks_about_the_group_that_will_be_returned() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-reopen-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made =
        call(&hub, "lead", "create_group", &json!({"name": "Plain", "topic": "Keep", "members": ["dev", "lead"]}))
            .await
            .unwrap();
    let id = made["group"]["id"].as_str().unwrap().to_owned();
    hub.ceilings.set("lead", codync_network::Access::Ask);

    let mut commands = hub.attach_bot_for_test("lead");
    let call_hub = hub.clone();
    let task = tokio::spawn(async move {
        call(
            &call_hub,
            "lead",
            "create_group",
            &json!({"name": "Again", "topic": "Different", "members": ["lead", "dev"]}),
        )
        .await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { title, detail, reply } = cmd {
            assert_eq!(title, "Open group Plain", "{title}");
            assert!(detail.contains("Name: Plain"), "{detail}");
            assert!(detail.contains("Topic: Keep"), "{detail}");
            assert!(!detail.contains("Again") && !detail.contains("Different"), "{detail}");
            break reply;
        }
    };
    reply.send(true).unwrap();
    let got = task.await.unwrap().unwrap();
    assert_eq!(got["group"]["id"], id);
    assert_eq!(got["group"]["name"], "Plain");
    assert_eq!(got["group"]["topic"], "Keep");
    assert!(notices(&hub, "lead").ends_with(&[json!("Opened group Plain")]), "{:?}", notices(&hub, "lead"));
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Same member list with a name/topic change is a real change, not "nothing to change".
#[tokio::test]
async fn the_same_members_still_allow_a_name_or_topic_change() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-same-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made = call(&hub, "lead", "create_group", &json!({"name": "Crew", "topic": "Old", "members": ["lead", "dev"]}))
        .await
        .unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();
    let changed = call(
        &hub,
        "lead",
        "update_group",
        &json!({"groupId": gid, "members": ["lead", "dev"], "name": "Squad", "topic": "New"}),
    )
    .await
    .unwrap();
    assert_eq!(changed["group"]["name"], "Squad");
    assert_eq!(changed["group"]["topic"], "New");
    assert_eq!(changed["group"]["members"].as_array().unwrap().len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A member deleted while the create card waits must refuse the create, not silently make a short group.
#[tokio::test]
async fn a_member_deleted_before_create_allow_is_refused() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-create-race-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    hub.ceilings.set("lead", codync_network::Access::Ask);
    let mut commands = hub.attach_bot_for_test("lead");
    let create_hub = hub.clone();
    let task = tokio::spawn(async move {
        call(&create_hub, "lead", "create_group", &json!({"name": "Crew", "members": ["dev"]})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { reply, .. } = cmd {
            break reply;
        }
    };
    hub.store.delete_bot("dev").unwrap();
    reply.send(true).unwrap();
    let err = task.await.unwrap().unwrap_err().to_string();
    assert!(err.contains("unknown or unavailable bot dev"), "{err}");
    assert!(group_list(&hub).unwrap().is_empty(), "no short group was created");
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A member deleted while the update card waits must refuse the add, not silently drop that member.
#[tokio::test]
async fn a_member_deleted_before_update_allow_is_refused() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-update-race-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made = call(&hub, "lead", "create_group", &json!({"name": "Crew", "members": ["dev"]})).await.unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();
    hub.ceilings.set("lead", codync_network::Access::Ask);
    let mut commands = hub.attach_bot_for_test("lead");
    let update_hub = hub.clone();
    let update_gid = gid.clone();
    let task = tokio::spawn(async move {
        call(&update_hub, "lead", "update_group", &json!({"groupId": update_gid, "addMembers": ["lead"]})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { reply, .. } = cmd {
            break reply;
        }
    };
    // `lead` is the caller and a member of no group here; delete it while the card waits.
    hub.store.delete_bot("lead").unwrap();
    reply.send(true).unwrap();
    let err = task.await.unwrap().unwrap_err().to_string();
    assert!(err.contains("unknown or unavailable bot lead"), "{err}");
    let members = hub.store.bot(&gid).unwrap().unwrap().config.members;
    assert_eq!(members, ["dev".to_owned()], "no member was silently dropped or added");
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A member deleted while an `update_group` (`members` replacement) card waits must refuse, not drop it.
#[tokio::test]
async fn a_member_deleted_before_update_replace_allow_is_refused() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-replace-race-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made = call(&hub, "lead", "create_group", &json!({"name": "Crew", "members": ["dev"]})).await.unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();
    hub.ceilings.set("lead", codync_network::Access::Ask);
    let mut commands = hub.attach_bot_for_test("lead");
    let update_hub = hub.clone();
    let update_gid = gid.clone();
    let task = tokio::spawn(async move {
        call(&update_hub, "lead", "update_group", &json!({"groupId": update_gid, "members": ["dev", "lead"]})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { reply, .. } = cmd {
            break reply;
        }
    };
    hub.store.delete_bot("lead").unwrap();
    reply.send(true).unwrap();
    let err = task.await.unwrap().unwrap_err().to_string();
    assert!(err.contains("unknown or unavailable bot lead"), "{err}");
    let members = hub.store.bot(&gid).unwrap().unwrap().config.members;
    assert_eq!(members, ["dev".to_owned()], "no member was silently dropped");
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Reopening an existing group must refuse if that group was deleted while the card waited — never create a new one.
#[tokio::test]
async fn reopening_a_group_refuses_if_target_was_deleted_while_card_waited() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-reopen-del-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made = call(&hub, "lead", "create_group", &json!({"name": "Plain", "members": ["dev", "lead"]})).await.unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();
    hub.ceilings.set("lead", codync_network::Access::Ask);
    let mut commands = hub.attach_bot_for_test("lead");
    let call_hub = hub.clone();
    let task = tokio::spawn(async move {
        call(&call_hub, "lead", "create_group", &json!({"name": "Again", "members": ["lead", "dev"]})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { title, reply, .. } = cmd {
            assert_eq!(title, "Open group Plain");
            break reply;
        }
    };
    hub.delete_bot(&gid).unwrap();
    reply.send(true).unwrap();
    let err = task.await.unwrap().unwrap_err();
    assert_eq!(err.downcast_ref::<Refused>().map(|r| r.category), Some("stale"));
    assert!(err.to_string().contains("removed while your card was up"), "{err}");
    assert!(group_list(&hub).unwrap().is_empty(), "must not fall back to creating a new group");
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Reopening an existing group must refuse if the target group's setup or members changed while the card waited.
#[tokio::test]
async fn reopening_a_group_refuses_if_target_changed_while_card_waited() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-reopen-chg-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made =
        call(&hub, "lead", "create_group", &json!({"name": "Plain", "topic": "Keep", "members": ["dev", "lead"]}))
            .await
            .unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();
    hub.ceilings.set("lead", codync_network::Access::Ask);
    let mut commands = hub.attach_bot_for_test("lead");
    let call_hub = hub.clone();
    let task = tokio::spawn(async move {
        call(&call_hub, "lead", "create_group", &json!({"name": "Again", "members": ["lead", "dev"]})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { title, reply, .. } = cmd {
            assert_eq!(title, "Open group Plain");
            break reply;
        }
    };
    hub.update_bot(&json!({"id": gid, "name": "Renamed"})).unwrap();
    reply.send(true).unwrap();
    let err = task.await.unwrap().unwrap_err();
    assert_eq!(err.downcast_ref::<Refused>().map(|r| r.category), Some("stale"));
    assert!(err.to_string().contains("group changed while your card was up"), "{err}");
    assert_eq!(group_list(&hub).unwrap().len(), 1);
    assert_eq!(group_list(&hub).unwrap()[0]["name"], "Renamed");
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Creating a new group must refuse if a group with the same members appeared while the card waited.
#[tokio::test]
async fn creating_a_group_refuses_if_matching_group_appeared_while_card_waited() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-create-dup-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    hub.ceilings.set("lead", codync_network::Access::Ask);
    let mut commands = hub.attach_bot_for_test("lead");
    let call_hub = hub.clone();
    let task = tokio::spawn(async move {
        call(&call_hub, "lead", "create_group", &json!({"name": "Crew", "members": ["dev", "lead"]})).await
    });
    let reply = loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await.unwrap().unwrap();
        if let Cmd::Approve { title, reply, .. } = cmd {
            assert_eq!(title, "Create group Crew");
            break reply;
        }
    };
    let existing: BotConfig = serde_json::from_value(json!({
        "id": "", "name": "Existing", "kind": "group", "members": ["lead", "dev"]
    }))
    .unwrap();
    hub.create_bot(existing).unwrap();
    reply.send(true).unwrap();
    let err = task.await.unwrap().unwrap_err();
    assert_eq!(err.downcast_ref::<Refused>().map(|r| r.category), Some("stale"));
    assert!(err.to_string().contains("already exists"), "{err}");
    assert_eq!(group_list(&hub).unwrap().len(), 1);
    assert_eq!(group_list(&hub).unwrap()[0]["name"], "Existing");
    assert!(notices(&hub, "lead").is_empty(), "must not emit a Created notice");
    drop(commands);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Reordering members is a real change (the room asks members in list order), while identical order is a no-op.
#[tokio::test]
async fn updating_group_member_order_is_a_real_change() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-order-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let hub = hub(&dir);
    let made = call(&hub, "lead", "create_group", &json!({"name": "Crew", "members": ["lead", "dev"]})).await.unwrap();
    let gid = made["group"]["id"].as_str().unwrap().to_owned();

    // Exact same order with no other fields has nothing to change.
    let err = call(&hub, "lead", "update_group", &json!({"groupId": gid, "members": ["lead", "dev"]}))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("nothing to change"), "{err}");

    // Same order with a rename skips `members` and updates only `name`.
    let renamed =
        call(&hub, "lead", "update_group", &json!({"groupId": gid, "members": ["lead", "dev"], "name": "Squad"}))
            .await
            .unwrap();
    assert_eq!(renamed["group"]["name"], "Squad");
    assert_eq!(
        notices(&hub, "lead").last().unwrap(),
        &json!("Updated Crew: name"),
        "members was a no-op so only name appears"
    );

    // Reversed order is a real change even with no name/topic change.
    let reordered =
        call(&hub, "lead", "update_group", &json!({"groupId": gid, "members": ["dev", "lead"]})).await.unwrap();
    let ids: Vec<&str> =
        reordered["group"]["members"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["dev", "lead"]);
    assert_eq!(notices(&hub, "lead").last().unwrap(), &json!("Updated Squad: members"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Storage lookup errors in `member_names` and `group_list` must propagate, not be swallowed as bare ids or `(unknown)`.
#[test]
fn group_helpers_propagate_store_lookup_errors() {
    let dir = std::env::temp_dir().join(format!("codync-manage-group-err-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("t.db");
    let store = Store::open(&db).unwrap();
    for (id, manage) in [("lead", true), ("dev", false)] {
        let cfg: BotConfig = serde_json::from_value(json!({"id": id, "name": id, "backend": "claude",
            "cwd": dir.to_string_lossy(), "manageTeam": manage}))
        .unwrap();
        store.save_bot(&cfg).unwrap();
    }
    let crew: BotConfig = serde_json::from_value(json!({"id": "crew", "name": "Crew", "kind": "group",
        "members": ["dev"]}))
    .unwrap();
    store.save_bot(&crew).unwrap();
    let hub = Hub::new(store, "manage-err-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);

    // A missing bot is not a storage error and falls back cleanly.
    assert_eq!(groups::member_names(&hub, &["missing".to_owned()]).unwrap(), "missing");
    assert_eq!(group_list(&hub).unwrap()[0]["members"][0]["name"], "dev");

    // Put a non-integer `rev` on a bot row so `store.bot("dev")` fails with a SQLite column-type error.
    rusqlite::Connection::open(&db).unwrap().execute("UPDATE bots SET rev = 'bad' WHERE id = 'dev'", []).unwrap();
    assert!(groups::member_names(&hub, &["dev".to_owned()]).is_err(), "member_names must not swallow store errors");
    assert!(group_list(&hub).is_err(), "group_list must not swallow store errors");
    drop(hub);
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
