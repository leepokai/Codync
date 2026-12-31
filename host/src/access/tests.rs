use super::migrate::{Old, rows as migrated};
use super::switches::ON;
use super::*;
use crate::store::{BotConfig, Store};

fn store() -> Store {
    let dir = std::env::temp_dir().join(format!("codync-access-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    Store::open(&dir.join("test.db")).unwrap()
}

fn bot(id: &str) -> BotConfig {
    BotConfig { id: id.into(), name: id.into(), ..crate::chat::calls::context::tests::bot(id, id, "/nowhere") }
}

fn cloud() -> Sender {
    Sender::Cloud("https://chatgpt.com/client.json".into())
}

#[tokio::test]
async fn a_table_saved_keeps_the_rows_of_a_network_the_apps_dont_show() {
    let hub = crate::chat::calls::context::tests::hub();
    let hidden = Row { network: Some("away".into()), ..Row::new("*@laptop", "*", Level::Deny) };
    change(&hub.store, |rows| {
        rows.push(hidden.clone());
        Ok(())
    })
    .unwrap();
    let rows = serde_json::json!([{"from": "session:*", "to": "*", "access": "ask"}]);
    api::set(&hub, &rows, &Value::Null).await.unwrap();
    assert_eq!(load(&hub.store), [Row::new("session:*", "*", Level::Ask), hidden.clone()], "its rules stay");
    let theirs = serde_json::json!([{"from": "*@laptop", "to": "*", "access": "allow", "network": "away"}]);
    assert!(api::set(&hub, &theirs, &Value::Null).await.is_err(), "and the apps can't write them");
}

#[test]
fn a_bots_switch_off_wins_over_a_row_naming_one_assistant() {
    let rows = vec![
        Row::new("cloud:https://chatgpt.com/client.json", "*", Level::Auto),
        Row::new("cloud:*", "b1", Level::Deny),
    ];
    assert_eq!(on_bot_in(&rows, &cloud(), &bot("b1"), None), Level::Deny);
    assert_eq!(on_bot_in(&rows, &cloud(), &bot("b2"), None), Level::Auto);
}

#[test]
fn one_scale_maps_onto_the_networks_and_the_stricter_wins() {
    assert!(
        Level::Deny < Level::Read && Level::Read < Level::Ask && Level::Ask < Level::Auto && Level::Auto < Level::Allow
    );
    for access in [Access::Allow, Access::Auto, Access::Ask, Access::Deny] {
        assert_eq!(Level::of(access).access(), access);
    }
    assert_eq!(Level::Read.access(), Access::Deny, "read sends nothing");
    assert_eq!(stricter(Access::Allow, Access::Ask), Access::Ask);
    assert_eq!(stricter(Access::Auto, Access::Deny), Access::Deny);
    assert_eq!(Level::parse("readOnly"), Some(Level::Read), "threads stored before the table");
    assert_eq!(Level::parse("full"), Some(Level::Allow));
    assert_eq!(serde_json::to_value(Level::Read).unwrap(), "read");
}

#[test]
fn the_first_row_that_matches_decides_and_each_sender_has_its_default() {
    let rows = vec![
        Row::new("cloud:*", "reviewer", Level::Deny),
        Row::new("cloud:https://chatgpt.com/client.json", "*", Level::Read),
        Row::new("cloud:*", "*", Level::Auto),
        Row::new("session:api-claude", "*", Level::Ask),
    ];
    assert_eq!(level(&rows, &cloud(), &["b1", "reviewer"]), Level::Deny, "by its address");
    assert_eq!(level(&rows, &cloud(), &["coder"]), Level::Read, "its own row before *");
    assert_eq!(level(&rows, &Sender::Cloud("other".into()), &["coder"]), Level::Auto);
    assert_eq!(level(&rows, &Sender::Session("API-Claude".into()), &["coder"]), Level::Ask, "addresses ignore case");
    assert_eq!(level(&rows, &Sender::Session("web-codex".into()), &["coder"]), Level::Auto, "a session's default");
    assert_eq!(level(&[], &Sender::App("a".into()), &["coder"]), Level::Auto, "an app's default");
    assert_eq!(level(&[], &cloud(), &["coder"]), Level::Deny, "a cloud assistant's: until the user lets them in");
    let narrow = [Row::new("cloud:*", "*", Level::Deny), Row::new("cloud:*", "b1", Level::Auto)];
    assert_eq!(widest(&narrow, &cloud()), Level::Auto, "one bot open lets the call in");
}

#[test]
fn rows_of_one_kind_sort_specific_first_and_another_computers_keep_their_order() {
    let s = store();
    let deny_server = Row { network: Some("network".into()), ..Row::new("*@server", "*", Level::Deny) };
    let allow_lead = Row { network: Some("network".into()), ..Row::new("lead@server", "reviewer", Level::Allow) };
    change(&s, |rows| {
        rows.extend([
            Row::new("cloud:*", "*", Level::Auto),
            deny_server.clone(),
            allow_lead.clone(),
            Row::new("cloud:*", "b1", Level::Deny),
            Row::new("cloud:c", "*", Level::Ask),
        ]);
        Ok(())
    })
    .unwrap();
    let froms: Vec<(String, String)> = load(&s).into_iter().map(|r| (r.from, r.to)).collect();
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        froms,
        [
            pair("cloud:c", "*"),
            pair("cloud:*", "b1"),
            pair("cloud:*", "*"),
            pair("*@server", "*"),
            pair("lead@server", "reviewer")
        ]
    );
    let rules = network_rules(&s, "network");
    assert_eq!(rules, [deny_server.rule().unwrap(), allow_lead.rule().unwrap()], "the node gets them as they were");
    set_network(&s, "network", &rules[1..]).unwrap();
    assert_eq!(network_rules(&s, "network").len(), 1);
    drop_network(&s, "network").unwrap();
    assert_eq!(network_rules(&s, "network"), []);
}

#[test]
fn the_older_switch_puts_the_cloud_rows_aside_and_brings_them_back() {
    let s = store();
    set_assistants(&s, true).unwrap();
    assert_eq!(load(&s), [Row::new("cloud:*", "*", ON)]);
    assert_eq!(ON, Level::Auto, "on is the default every sender that can be held to it gets");
    change(&s, |rows| {
        rows.push(Row::new("cloud:c", "*", Level::Ask));
        Ok(())
    })
    .unwrap();
    set_open_to_cloud(&s, "b1", false).unwrap();
    let before = load(&s);
    set_assistants(&s, false).unwrap();
    assert!(!assistants_on(&s));
    assert!(!open_to_cloud(&load(&s), &bot("b1")), "a bot's own switch stays as it was");
    set_assistants(&s, true).unwrap();
    assert_eq!(load(&s), before, "off and on again restores what was there");
    reset_cloud(&s).unwrap();
    assert!(!assistants_on(&s), "out of the account");
    set_assistants(&s, true).unwrap();
    assert!(load(&s).contains(&Row::new("cloud:*", "*", ON)), "the next account starts at the default, asked again");
}

/// What an app's editor sends back: the whole table as `networkView` shows it, catch-alls included.
fn save_as_shown(s: &Store, extra: Option<Row>) {
    change(s, |rows| {
        for (from, level) in [("cloud:*", Level::Deny), ("session:*", Level::Auto)] {
            if !rows.iter().any(|r| r.from == from && r.is_catch_all()) {
                rows.push(Row::new(from, ANY, level));
            }
        }
        rows.extend(extra);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_table_saved_as_shown_keeps_the_older_switch_working() {
    let s = store();
    save_as_shown(&s, Some(Row::new("session:*", "b1", Level::Ask)));
    set_assistants(&s, true).unwrap();
    assert!(assistants_on(&s), "the shown deny catch-all doesn't shadow on");
    let cloud: Vec<Row> = load(&s).into_iter().filter(|r| r.kind() == Kind::Cloud).collect();
    assert_eq!(cloud, [Row::new("cloud:*", ANY, ON)]);

    set_open_to_cloud(&s, "b2", false).unwrap();
    save_as_shown(&s, None);
    let before = load(&s);
    set_assistants(&s, false).unwrap();
    set_assistants(&s, true).unwrap();
    assert_eq!(load(&s), before, "off and on again after a save: nothing doubled or brought back");
}

#[test]
fn a_bot_opened_while_cloud_assistants_are_off_stays_open_when_they_come_back() {
    let s = store();
    set_assistants(&s, true).unwrap();
    set_open_to_cloud(&s, "b1", false).unwrap();
    set_assistants(&s, false).unwrap();
    set_open_to_cloud(&s, "b1", true).unwrap();
    set_assistants(&s, true).unwrap();
    assert!(open_to_cloud(&load(&s), &bot("b1")), "the rows put aside don't close it again");
}

#[test]
fn the_bots_whose_switch_a_table_change_flips_are_named() {
    let closed = |bot: &str| Row::new("cloud:*", bot, Level::Deny);
    let before = vec![closed("b1"), closed("b2")];
    let after = vec![closed("b2"), closed("b3"), Row::new("cloud:*", "b4", Level::Read)];
    assert_eq!(switched(&before, &after), ["b1", "b3"]);
}

#[test]
fn a_bots_switch_is_one_row_and_the_box_of_threads_is_never_open() {
    let s = store();
    assert!(open_to_cloud(&load(&s), &bot("b1")));
    set_open_to_cloud(&s, "b1", false).unwrap();
    set_open_to_cloud(&s, "b1", false).unwrap();
    assert_eq!(load(&s), [Row::new("cloud:*", "b1", Level::Deny)], "once");
    set_open_to_cloud(&s, "b1", true).unwrap();
    assert_eq!(load(&s), []);
    let all = [Row::new("cloud:*", "*", Level::Allow)];
    let plain = BotConfig { plain: true, ..bot("box") };
    assert_eq!(on_bot_in(&all, &cloud(), &plain, None), Level::Deny);
    assert!(!open_to_cloud(&all, &plain));
    assert_eq!(on_bot_in(&all, &Sender::Session("s".into()), &plain, None), Level::Auto, "a session's is open");
}

#[test]
fn a_table_is_checked_before_it_replaces_the_old_one() {
    let computer = |access| Row { network: Some("n".into()), ..Row::new("*@laptop", "*", access) };
    assert!(check(&[computer(Level::Auto)], false).is_ok());
    assert!(check(&[computer(Level::Read)], false).is_err(), "another computer can't be held to read only");
    assert!(check(&[Row::new("*@laptop", "*", Level::Auto)], false).is_err(), "it names its network");
    assert!(check(&[Row::new("cloud:*", "*", Level::Deny)], false).is_ok());
    let refused = check(&[Row::new("cloud:*", "*", Level::Auto)], false).unwrap_err();
    assert!(refused.to_string().contains("isn't in your Codync account"), "{refused}");
    assert!(check(&[Row::new("cloud:*", "*", Level::Auto)], true).is_ok());
    assert!(check(&[Row::new("app:", "*", Level::Auto)], true).is_err(), "it names whom it is from");
    assert!(check(&[Row::new("session:a b", "*", Level::Auto)], true).is_err());
    let many = vec![computer(Level::Deny); codync_network::rules::MAX_RULES + 1];
    assert!(check(&many, true).is_err());
    let counted = counts(&[Row::new("cloud:*", "*", Level::Auto), computer(Level::Deny), computer(Level::Deny)]);
    assert_eq!(
        (&counted["cloud_auto"], &counted["computer_deny"], &counted["rows"]),
        (&1.into(), &2.into(), &3.into())
    );
}

#[test]
fn a_row_between_two_apps_holds_one_direction_and_never_a_bot() {
    let app = |id: &str| Sender::App(id.into());
    let rows = vec![Row::new("app:x", "app:y", Level::Allow), Row::new("app:x", "*", Level::Read)];
    assert!(check(&rows, false).is_ok());
    assert_eq!(between_apps(&rows, &app("x"), &app("y")), Some(Level::Allow));
    assert_eq!(between_apps(&rows, &app("y"), &app("x")), None, "the other way is its own row");
    assert_eq!(between_apps(&rows, &app("x"), &app("z")), None, "a row to any bot names no app");
    assert_eq!(level(&rows, &app("x"), &["y"]), Level::Read, "a bot by that id isn't the app");
    assert_eq!(widest(&rows, &app("x")), Level::Read, "and it lets the app at no bot");
    for (from, to) in
        [("app:x", "app:x"), ("app:*", "app:y"), ("app:x", "app:*"), ("app:x", "app:"), ("session:*", "app:y")]
    {
        assert!(check(&[Row::new(from, to, Level::Ask)], true).is_err(), "{from} → {to}");
    }
    let computer = Row { network: Some("n".into()), ..Row::new("*@laptop", "app:y", Level::Ask) };
    assert!(check(&[computer], true).is_err());
    assert_eq!(counts(&rows)["app_to_app_allow"], 1);

    let s = store();
    let both = vec![Row::new("app:x", "app:y", Level::Deny), Row::new("app:y", "app:x", Level::Deny)];
    change(&s, |rows| {
        rows.extend(both);
        rows.push(Row::new("app:x", "*", Level::Ask));
        Ok(())
    })
    .unwrap();
    assert!(forget(&s, Kind::App, "y").unwrap());
    assert_eq!(load(&s), [Row::new("app:x", "*", Level::Ask)], "a disconnected app leaves no row either way");
}

/// What the settings before the table let `sender` do with a bot, for each tool class: whether a read, a message, a
/// thread at `min`, the owner's work went through, and at what (the widest path).
#[derive(Clone, Copy, Debug)]
struct Allowed {
    reads: bool,
    sends: bool,
    starts: bool,
    owner_work: bool,
    /// The most a turn it started could do: Allow for a message (no ceiling then), else the worker level.
    widest: Level,
}

fn old_cloud(cloud_on: bool, open: bool, cloud_level: Level, max: Level) -> Allowed {
    let worker = cloud_level.min(max);
    let on = cloud_on && open;
    Allowed {
        reads: on,
        sends: on,
        starts: on && worker >= Level::Ask,
        owner_work: on && worker == Level::Allow,
        widest: if on { Level::Allow } else { Level::Deny },
    }
}

fn old_session(local: Level, max: Level) -> Allowed {
    let worker = local.min(max);
    Allowed {
        reads: true,
        sends: true,
        starts: worker >= Level::Ask,
        owner_work: worker == Level::Allow,
        widest: Level::Allow,
    }
}

fn old_app(level: Level, max: Level) -> Allowed {
    let worker = level.min(max);
    Allowed {
        reads: true,
        sends: false,
        starts: worker >= Level::Ask,
        owner_work: worker == Level::Allow,
        widest: worker,
    }
}

/// Never wider than the old widest path; never refusing what the old settings allowed, but for what decision 1 and
/// the plan's table take away on purpose: Allow (the owner's work) for anything but an app the user set to Full, and a
/// session the user set to Read only can't message bots any more (read sends nothing).
fn holds(new: Level, old: Allowed, read_only_session: bool) {
    assert!(new <= old.widest, "{new:?} is wider than {old:?}");
    assert!(new != Level::Allow || old.owner_work, "never Allow from a migration that didn't have it: {old:?}");
    if old.reads {
        assert!(new >= Level::Read, "{old:?} could read, {new:?} can't");
    }
    if old.sends && !read_only_session {
        assert!(new.sends(), "{old:?} could message, {new:?} can't");
    }
    if old.starts {
        assert!(new >= Level::Ask, "{old:?} could start threads, {new:?} can't");
    }
}

#[test]
fn migration_never_widens_and_never_refuses_what_the_old_settings_allowed() {
    let levels = [Level::Read, Level::Ask, Level::Auto, Level::Allow];
    for cloud_on in [false, true] {
        for open in [false, true] {
            for max in levels {
                for local in levels {
                    for app in levels {
                        for cloud_level in levels {
                            let old = Old {
                                cloud_on,
                                closed: if open { Vec::new() } else { vec!["b1".into()] },
                                max,
                                local,
                                apps: vec![("a".into(), app)],
                                networks: Vec::new(),
                            };
                            let rows = migrated(&old);
                            let b1 = bot("b1");
                            let on = |sender: &Sender| on_bot_in(&rows, sender, &b1, None);
                            holds(on(&cloud()), old_cloud(cloud_on, open, cloud_level, max), false);
                            let session = old_session(local, max);
                            holds(on(&Sender::Session("s".into())), session, local.min(max) == Level::Read);
                            holds(on(&Sender::App("a".into())), old_app(app, max), false);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn migration_keeps_each_networks_rules_in_order_and_an_app_at_full_only_where_the_user_said_so() {
    let rules = vec![
        Rule::new(Access::Allow, "lead@server", "reviewer").unwrap(),
        Rule::new(Access::Deny, "*@server", "*").unwrap(),
    ];
    let old = Old {
        cloud_on: true,
        closed: vec!["b1".into()],
        max: Level::Allow,
        local: Level::Allow,
        apps: vec![("full".into(), Level::Allow), ("ask".into(), Level::Ask), ("auto".into(), Level::Auto)],
        networks: vec![("network".into(), rules.clone())],
    };
    let rows = migrated(&old);
    assert_eq!(
        rows,
        [
            Row::new("cloud:*", "b1", Level::Deny),
            Row::new("cloud:*", "*", Level::Auto),
            Row::new("app:full", "*", Level::Allow),
            Row::new("app:ask", "*", Level::Ask),
            Row::of_rule(&rules[0], "network"),
            Row::of_rule(&rules[1], "network"),
        ],
        "sessions stay at the Auto default, an Auto app needs no row"
    );
    let under_auto = migrated(&Old { max: Level::Auto, ..old });
    assert!(!under_auto.iter().any(|r| r.from == "app:full"), "Full under the Auto maximum was Auto, the default");
}

/// The view's rows of group `kind`.
fn rows_of(view: &Value, kind: &str) -> Vec<Value> {
    let groups = view.as_array().unwrap();
    groups.iter().find(|g| g["kind"] == kind).unwrap()["rows"].as_array().unwrap().clone()
}

/// The whole table as a client sends it back: the terminal UI every row as it came, an older desktop app its three
/// parts alone.
fn sent_back(view: &Value, stripped: bool) -> Vec<Value> {
    let rows = view.as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone());
    let strip = |r: Value| serde_json::json!({"from": r["from"], "to": r["to"], "access": r["access"]});
    rows.map(|r| if stripped { strip(r) } else { r }).collect()
}

fn set_row(rows: &mut [Value], from: &str, to: &str, access: &str) {
    let row = rows.iter_mut().find(|r| r["from"] == from && r["to"] == to).expect("the row is shown");
    row["access"] = access.into();
}

async fn save(hub: &crate::hub::Hub, rows: Vec<Value>) {
    api::set(hub, &rows.into(), &Value::Null).await.unwrap();
}

#[tokio::test]
async fn the_defaults_are_listed_last_with_the_level_they_go_back_to() {
    let hub = crate::chat::calls::context::tests::hub();
    crate::chat::team::control::clients::let_in(&hub.store, &["x"], &[]);
    let view = api::view(&hub);
    let app = rows_of(&view, "app");
    let shown: Vec<_> = app.iter().map(|r| (r["from"].as_str().unwrap(), r["to"].as_str().unwrap())).collect();
    assert_eq!(shown, [("app:x", "*"), ("app:*", "app:*"), ("app:*", "*")]);
    assert_eq!((&app[0]["inherited"], &app[0]["default"]), (&true.into(), &false.into()), "filled in, as before");
    assert!(app[0].get("defaultLevel").is_none());
    assert_eq!(
        (&app[1]["access"], &app[1]["defaultLevel"], &app[1]["default"]),
        (&"allow".into(), &"allow".into(), &true.into())
    );
    assert_eq!(
        (&app[1]["label"], &app[1]["toLabel"], &app[1]["toKind"]),
        (&"Any app".into(), &"Any app".into(), &"app".into())
    );
    assert_eq!(
        (&app[2]["access"], &app[2]["defaultLevel"], &app[2]["label"]),
        (&"auto".into(), &"auto".into(), &"Any app".into())
    );
    assert_eq!(rows_of(&view, "cloud")[0]["defaultLevel"], "deny");
    assert_eq!(rows_of(&view, "session")[0]["defaultLevel"], "auto");
    let local = view.as_array().unwrap().last().unwrap();
    assert_eq!(
        (&local["kind"], &local["access"], &local["defaultLevel"]),
        (&"local".into(), &"allow".into(), &"allow".into())
    );
    assert_eq!(local["rows"], serde_json::json!([]), "nothing for an older app to send back");

    // Changed, then put back.
    for (from, to) in [("app:*", "*"), ("app:*", "app:*"), ("session:*", "*")] {
        let mut rows = sent_back(&api::view(&hub), true);
        set_row(&mut rows, from, to, "ask");
        save(&hub, rows.clone()).await;
        let now = api::view(&hub);
        let all = sent_back(&now, false);
        let row = all.iter().find(|r| r["from"] == from && r["to"] == to).unwrap();
        assert_eq!((&row["access"], &row["default"]), (&"ask".into(), &false.into()), "{from} → {to}");
        set_row(&mut rows, from, to, row["defaultLevel"].as_str().unwrap());
        save(&hub, rows).await;
        let all = sent_back(&api::view(&hub), false);
        assert_eq!(all.iter().find(|r| r["from"] == from && r["to"] == to).unwrap()["default"], true);
    }
}

#[tokio::test]
async fn an_app_without_its_own_level_follows_the_default_and_one_with_its_own_stays() {
    for stripped in [true, false] {
        let hub = crate::chat::calls::context::tests::hub();
        crate::chat::team::control::clients::let_in(&hub.store, &["x", "y"], &[]);
        change(&hub.store, |rows| {
            rows.push(Row::new("app:y", "*", Level::Auto));
            Ok(())
        })
        .unwrap();
        let of = |id: &str| level(&load(&hub.store), &Sender::App(id.into()), &[]);
        // Any other edit leaves the app that follows the default out of the table, and the new rows in it.
        let mut rows = sent_back(&api::view(&hub), stripped);
        set_row(&mut rows, "session:*", "*", "ask");
        set_row(&mut rows, "app:*", "app:*", "ask");
        save(&hub, rows).await;
        assert!(!load(&hub.store).iter().any(|r| r.from == "app:x"), "not pinned at today's default");
        assert!(load(&hub.store).contains(&Row::new("app:*", "app:*", Level::Ask)));
        let rows = sent_back(&api::view(&hub), stripped);
        save(&hub, rows).await;
        assert!(load(&hub.store).contains(&Row::new("app:*", "app:*", Level::Ask)), "sent back as it was");

        // The default lowered in the same save that sends the app at its old level.
        let mut rows = sent_back(&api::view(&hub), stripped);
        set_row(&mut rows, "app:*", "*", "deny");
        save(&hub, rows).await;
        assert_eq!((of("x"), of("y")), (Level::Deny, Level::Auto), "x follows, y keeps its own");

        // A level of its own, sent with the mark it was shown with, is the user's.
        let mut rows = sent_back(&api::view(&hub), stripped);
        set_row(&mut rows, "app:x", "*", "ask");
        save(&hub, rows).await;
        let mut rows = sent_back(&api::view(&hub), stripped);
        set_row(&mut rows, "app:*", "*", "auto");
        save(&hub, rows).await;
        assert_eq!(of("x"), Level::Ask);
        // Deleted, it follows the default again.
        let rows = sent_back(&api::view(&hub), stripped).into_iter().filter(|r| r["from"] != "app:x").collect();
        save(&hub, rows).await;
        assert_eq!(of("x"), Level::Auto);
    }
}

/// The terminal UI sets an app's level with `mcpClientUpdate`, then may send the table back with the row as it was
/// shown: marked as filled in, at the new level.
#[tokio::test]
async fn a_row_sent_back_marked_as_filled_in_never_undoes_the_apps_own_level() {
    let hub = crate::chat::calls::context::tests::hub();
    crate::chat::team::control::clients::let_in(&hub.store, &["x"], &[]);
    let mut rows = sent_back(&api::view(&hub), false);
    let grant = serde_json::from_value(serde_json::json!({"access": "ask"})).unwrap();
    crate::chat::team::control::clients::update(&hub, "x", grant).unwrap();
    set_row(&mut rows, "app:x", "*", "ask");
    assert_eq!(rows.iter().find(|r| r["from"] == "app:x").unwrap()["inherited"], true);
    save(&hub, rows).await;
    assert_eq!(level(&load(&hub.store), &Sender::App("x".into()), &[]), Level::Ask);
}

/// A row an older client wrote out at the default can't be told from the user's own: it stays, so a default raised
/// later never widens that app.
#[tokio::test]
async fn a_row_written_out_by_an_older_client_stays_when_the_default_is_raised() {
    let hub = crate::chat::calls::context::tests::hub();
    crate::chat::team::control::clients::let_in(&hub.store, &["x"], &[]);
    change(&hub.store, |rows| {
        rows.extend([Row::new("app:x", "*", Level::Auto), Row::new("session:*", "*", Level::Auto)]);
        Ok(())
    })
    .unwrap();
    let app = rows_of(&api::view(&hub), "app");
    assert!(app[0]["from"] == "app:x" && app[0].get("inherited").is_none(), "shown as a rule: {app:?}");
    let mut rows = sent_back(&api::view(&hub), true);
    set_row(&mut rows, "app:*", "*", "allow");
    save(&hub, rows).await;
    assert_eq!(level(&load(&hub.store), &Sender::App("x".into()), &[]), Level::Auto);
}

#[test]
fn the_row_for_any_two_apps_is_never_about_one_apps_own_threads() {
    let app = |id: &str| Sender::App(id.into());
    let rows = vec![Row::new("app:x", "app:y", Level::Auto), Row::new("app:*", "app:*", Level::Deny)];
    assert!(check(&rows, false).is_ok());
    assert_eq!(between_apps(&rows, &app("x"), &app("y")), Some(Level::Auto), "the pair's own row first");
    assert_eq!(between_apps(&rows, &app("y"), &app("x")), Some(Level::Deny));
    assert_eq!(between_apps(&rows, &app("x"), &app("X")), None, "its own threads talk freely");
    assert_eq!(level(&rows, &app("x"), &["b1"]), Level::Auto, "and it says nothing of a bot");
    assert_eq!(widest(&rows, &app("x")), Level::Auto);
}

#[tokio::test]
async fn this_computers_own_row_is_set_beside_the_table() {
    let hub = crate::chat::calls::context::tests::hub();
    assert_eq!(local_level(&hub.store), Level::Allow);
    let view = api::set(&hub, &Value::Null, &"ask".into()).await.unwrap();
    assert_eq!(view["accessRules"].as_array().unwrap().last().unwrap()["access"], "ask");
    save(&hub, sent_back(&api::view(&hub), false)).await;
    assert_eq!(local_level(&hub.store), Level::Ask, "a table sent back leaves it");
    assert!(api::set(&hub, &Value::Null, &"free".into()).await.is_err());
    assert!(api::set(&hub, &Value::Null, &Value::Null).await.is_err());
    assert_eq!(local_level(&hub.store), Level::Ask);
}

#[tokio::test]
async fn what_cant_be_read_is_never_wider_than_the_user_set() {
    let hub = crate::chat::calls::context::tests::hub();
    let network =
        serde_json::json!([{"id": "n", "name": "home", "connector": "public", "default_access": "sometimes"}]);
    hub.store.kv_set("networks", &network.to_string()).unwrap();
    assert_eq!(crate::network::saved::load(&hub.store)[0].default_access, Some(Access::Deny));
    for (key, text) in
        [(KV, "[{\"from\": \"app:*\", \"to\": \"*\", \"access\": \"sometimes\"}]"), (LOCAL_KV, "sometimes")]
    {
        hub.store.kv_set(key, text).unwrap();
    }
    let rows = load(&hub.store);
    for sender in [Sender::App("x".into()), Sender::Session("s".into()), cloud()] {
        assert_eq!(level(&rows, &sender, &["b1"]), Level::Deny, "{sender:?}");
    }
    let apps = [Sender::App("x".into()), Sender::App("y".into())];
    assert_eq!(between_apps(&rows, &apps[0], &apps[1]), Some(Level::Deny));
    assert_eq!(network_rules(&hub.store, "n"), [Rule::new(Access::Deny, ANY, ANY).unwrap()]);
    assert_eq!(local_level(&hub.store), Level::Deny);
    // The user's next change starts from what they see: everyone refused.
    set_open_to_cloud(&hub.store, "b1", true).unwrap();
    assert_eq!(level(&load(&hub.store), &Sender::App("x".into()), &[]), Level::Deny);
}

/// An address book: the bot b1, `coder` now, was `reviewer`; the bot gone, `tester`, is deleted; the session s1,
/// `api-claude-2` now, was `api-claude`; and `web-claude` was a session's that is forgotten.
fn addresses(s: &Store) {
    let book = serde_json::json!({"reviewer": "b1", "coder": "b1", "tester": "gone",
        "api-claude": "session:claude-code:s1", "web-claude": "session:claude-code:gone"});
    s.kv_set("network_handles", &book.to_string()).unwrap();
    s.save_bot(&BotConfig { name: "Tester".into(), ..bot("gone") }).unwrap();
    s.delete_bot("gone").unwrap();
    renamed(s, "api-claude-2", "Coder");
}

/// The session s1 takes `address`, and the bot b1 the name `name`.
fn renamed(s: &Store, address: &str, name: &str) {
    let mut book: Value = serde_json::from_str(&s.kv_get("network_handles").unwrap()).unwrap();
    book[address] = "session:claude-code:s1".into();
    s.kv_set("network_handles", &book.to_string()).unwrap();
    s.kv_set("network_sessions", &serde_json::json!({"claude-code:s1": {"address": address}}).to_string()).unwrap();
    s.save_bot(&BotConfig { name: name.into(), ..bot("b1") }).unwrap();
}

/// A rule names an agent here by its address, and holds for whom that was given to: a bot after its rename, a session
/// that came back under another one, and never whoever is called alike.
#[test]
fn a_row_stays_with_whom_its_address_was_given_to() {
    let s = store();
    addresses(&s);
    let theirs = |to: &str| Row { network: Some("n".into()), ..Row::new("*@laptop", to, Level::Deny) };
    change(&s, |rows| {
        rows.extend([
            Row::new("session:api-claude", "b1", Level::Deny),
            Row::new("session:web-claude", "*", Level::Ask),
            theirs("reviewer"),
            theirs("api-claude"),
            theirs("tester"),
            theirs("nobody"),
        ]);
        Ok(())
    })
    .unwrap();
    let rows = load(&s);
    assert_eq!(level(&rows, &Sender::parse(&s, "session:api-claude").unwrap(), &["b1"]), Level::Deny);
    assert_eq!(level(&rows, &Sender::Session("api-claude-2".into()), &["b1"]), Level::Deny);
    assert_eq!(
        level(&rows, &Sender::parse(&s, "session:web-claude").unwrap(), &[]),
        Level::Ask,
        "forgotten: as it was"
    );
    let to: Vec<String> = network_rules(&s, "n").into_iter().map(|rule| rule.to_agent).collect();
    assert_eq!(to, ["coder", "api-claude-2", "tester", "nobody"]);
    assert_eq!(
        sessions_named(&rows),
        ["api-claude-2", "web-claude", "b1", "coder", "api-claude-2", "tester", "nobody"]
    );
}

/// Rules made for one agent under two of its addresses: the looser one of an earlier address doesn't come back over the
/// stricter, also once the agent took yet another.
#[test]
fn another_address_never_frees_an_agent_from_a_rule() {
    let s = store();
    addresses(&s);
    let theirs = |from: &str, to: &str, access| Row { network: Some("n".into()), ..Row::new(from, to, access) };
    let rows = [
        Row::new("session:api-claude", "b1", Level::Allow),
        Row::new("session:api-claude-2", "*", Level::Deny),
        theirs("lead@laptop", "reviewer", Level::Allow),
        theirs("*", "coder", Level::Deny),
    ];
    s.kv_set(KV, &serde_json::to_string(&rows).unwrap()).unwrap();
    assert_eq!(load(&s), rows, "as they were");
    let lead = |to: &str| codync_network::rules::access(&network_rules(&s, "n"), Access::Auto, "laptop", "lead", to);
    assert_eq!(level(&load(&s), &Sender::Session("api-claude-2".into()), &["b1"]), Level::Deny);
    assert_eq!(lead("coder"), Access::Deny);
    renamed(&s, "api-claude-3", "Writer");
    assert_eq!(level(&load(&s), &Sender::Session("api-claude-3".into()), &["b1"]), Level::Deny);
    assert_eq!(lead("writer"), Access::Deny);
}

/// A rule for an earlier address holds beside one for the address of now: about someone else, or about fewer.
#[test]
fn a_rule_for_an_earlier_address_holds_beside_one_for_the_address_of_now() {
    let s = store();
    addresses(&s);
    let theirs = |from: &str, to: &str, access| Row { network: Some("n".into()), ..Row::new(from, to, access) };
    let rows = [
        theirs("lead@laptop", "coder", Level::Allow),
        theirs("*@laptop", "reviewer", Level::Deny),
        theirs("*@phone", "coder", Level::Allow),
        Row::new("session:api-claude", "b1", Level::Deny),
        Row::new("session:api-claude-2", "b2", Level::Allow),
    ];
    s.kv_set(KV, &serde_json::to_string(&rows).unwrap()).unwrap();
    let access = |agent: &str, computer: &str| {
        codync_network::rules::access(&network_rules(&s, "n"), Access::Auto, computer, agent, "coder")
    };
    assert_eq!(
        (access("lead", "laptop"), access("other", "laptop"), access("lead", "phone")),
        (Access::Allow, Access::Deny, Access::Allow)
    );
    let session = Sender::Session("api-claude-2".into());
    assert_eq!((level(&load(&s), &session, &["b1"]), level(&load(&s), &session, &["b2"])), (Level::Deny, Level::Allow));
}

/// The address book can't be read, so whom a rule names can't be told: everyone is refused, as with the table itself.
#[test]
fn rows_whose_agents_cant_be_told_refuse_everyone() {
    let s = store();
    let named = [Row::new("session:api-claude", "*", Level::Allow)];
    s.kv_set(KV, &serde_json::to_string(&named).unwrap()).unwrap();
    s.kv_set("network_handles", "not json").unwrap();
    assert_eq!(level(&load(&s), &Sender::Session("api-claude".into()), &[]), Level::Deny);
}
