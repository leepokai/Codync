use super::tools::{commands, only_looks, tools};
use super::*;

fn command(tool: &str, args: &Value) -> Vec<String> {
    commands(tool, args).unwrap().unwrap().command
}

#[test]
fn browser_tool_arrays_declare_items() {
    crate::mcp::tests::assert_tool_arrays_declare_items("browser", &tools());
}

#[test]
fn every_listed_tool_is_known() {
    let args = json!({"url": "https://a.test", "target": "@e1", "from": "@e1", "to": "@e2", "text": "x", "key": "Enter",
        "options": ["x"], "script": "1", "tab": "t1", "direction": "down", "action": "list", "files": ["a"]});
    for tool in tools().as_array().unwrap() {
        let mut args = args.clone();
        if let Some(first) = tool["inputSchema"]["properties"]["action"]["enum"][0].as_str() {
            args["action"] = first.into();
        }
        assert!(commands(tool["name"].as_str().unwrap(), &args).is_ok(), "{}", tool["name"]);
    }
    assert!(commands("launch", &json!({})).is_err());
}

#[test]
fn an_address_without_a_scheme_is_a_web_one() {
    for (given, opened) in [
        ("example.com/a?b=c:d", "https://example.com/a?b=c:d"),
        ("localhost:3000", "http://localhost:3000"),
        (" HTTP://a.test ", "HTTP://a.test"),
    ] {
        assert_eq!(command("navigate", &json!({"url": given})), ["open", "--", opened]);
    }
    for refused in ["file:///etc/hosts", "chrome://version", "/etc/hosts", "--profile", ""] {
        assert!(commands("navigate", &json!({"url": refused})).is_err(), "{refused}");
    }
}

#[test]
fn what_an_agent_names_is_never_read_as_an_option() {
    for target in ["e3", "@e3", "ref=e3"] {
        assert_eq!(command("hover", &json!({"target": target})), ["hover", "--", "@e3"]);
    }
    assert_eq!(command("fill", &json!({"target": "#a", "text": "--json"})), ["fill", "#a", "--", "--json"]);
    for (tool, args) in [
        ("click", json!({"target": "--new-tab"})),
        ("wait", json!({"target": "--fn"})),
        ("snapshot", json!({"within": "-x"})),
        ("tabs", json!({"action": "go_to", "tab": "new"})),
        ("scroll", json!({"direction": "--selector"})),
    ] {
        assert!(commands(tool, &args).is_err(), "{tool} {args}");
    }
}

#[test]
fn a_plan_thread_only_looks() {
    assert!(only_looks("navigate", &json!({})) && only_looks("downloads", &json!({"number": 1})));
    for (tool, args) in [("click", json!({})), ("evaluate", json!({})), ("downloads", json!({"save_to": "x"}))] {
        assert!(!only_looks(tool, &args), "{tool}");
    }
}

/// A hub with bot `mika`, its browser on, and the bot changed by `with`.
fn hub_with_mika(with: &Value) -> (Arc<Hub>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("codync-browser-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    let hub = Hub::new(store, "browser-test".into(), identity, "t".into(), 0);
    let mut mika = json!({"id": "mika", "name": "Mika", "backend": "claude", "cwd": "/nowhere", "browser": true});
    for (key, value) in with.as_object().unwrap() {
        mika[key] = value.clone();
    }
    hub.store.save_bot(&serde_json::from_value(mika).unwrap()).unwrap();
    (hub, dir)
}

async fn refusal(with: Value, tool: &str) -> String {
    let (hub, dir) = hub_with_mika(&with);
    let args = json!({"target": "@e1", "url": "https://a.test"});
    let refused = call::browser(&hub, "mika", tool, &args).await.unwrap_err().to_string();
    std::fs::remove_dir_all(dir).unwrap();
    refused
}

#[tokio::test]
async fn a_bot_without_the_switch_or_with_a_held_network_has_no_browser() {
    assert!(refusal(json!({"browser": false}), "navigate").await.contains("turned off for this bot"));
    let held = json!({"sandbox": {"hold": "codync", "network": "modelOnly"}});
    assert!(refusal(held, "navigate").await.contains("sandbox limits"));
    assert!(refusal(json!({"plan": true}), "click").await.starts_with("A plan thread may open and read pages"));
}

#[test]
fn a_card_the_user_went_away_from_is_still_there_to_answer() {
    let asked = ("card".to_owned(), "Done".to_owned());
    let mut card = Some(asked.clone());
    assert_eq!(user::settled(&mut card, user::HandedBack::Away), None);
    assert_eq!(user::settled(&mut card, user::HandedBack::User), Some(asked));
    assert_eq!(card, None);
}

/// Links are followed before the sandbox is asked, on the way in and on the way out.
#[cfg(unix)]
#[test]
fn files_go_in_and_out_only_where_the_bots_sandbox_lets_them() {
    let base = std::env::temp_dir().join(format!("codync-browser-{}", uuid::Uuid::new_v4()));
    for dir in ["open", "hidden", "other", "up", "down"] {
        std::fs::create_dir_all(base.join(dir)).unwrap();
    }
    let base = crate::remote_work::paths::real(&base);
    std::fs::write(base.join("open/cv.txt"), "me").unwrap();
    std::fs::write(base.join("hidden/key"), "key").unwrap();
    std::fs::write(base.join("down/1"), "soup").unwrap();
    std::os::unix::fs::symlink(base.join("hidden/key"), base.join("open/link")).unwrap();
    std::os::unix::fs::symlink(base.join("other"), base.join("open/out")).unwrap();
    let policy = codync_sandbox::Policy::default().write(base.join("open")).hide(base.join("hidden"));
    let held = Some(&policy);

    let staged = files::staged(held, &base.join("open/cv.txt"), &base.join("up")).unwrap();
    assert_eq!(std::fs::read_to_string(&staged).unwrap(), "me");
    assert!(staged.starts_with(base.join("up")) && staged.ends_with("cv.txt"));
    for hidden in ["hidden/key", "open/link"] {
        let why = files::staged(held, &base.join(hidden), &base.join("up")).unwrap_err().to_string();
        assert!(why.contains("sandbox can read"), "{hidden}: {why}");
    }

    let save = |to: &str| files::saved(held, &base.join("down/1"), base.join(to), "menu.txt");
    assert_eq!(save("open").unwrap(), base.join("open/menu.txt"));
    assert_eq!(std::fs::read_to_string(base.join("open/menu.txt")).unwrap(), "soup");
    assert!(save("open/menu.txt").is_err(), "never over a file that is there");
    for to in ["other/a.txt", "open/out", "open/out/a.txt"] {
        let why = save(to).unwrap_err().to_string();
        assert!(why.contains("sandbox can change"), "{to}: {why}");
    }
    assert_eq!(std::fs::read_dir(base.join("other")).unwrap().count(), 0, "nothing left there");
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn browser_preferences_survive_restart_and_never_grant_another_bot_access() {
    let (hub, dir) = hub_with_mika(&json!({"browser":false}));
    let state = || hub.browsers.state()["preferences"].clone();
    assert_eq!(state(), json!({"idleMinutes":10, "mutedBots":[]}));
    for body in [
        json!({"idleMinutes":0}),
        json!({"idleMinutes":30,"botId":"mika"}),
        json!({"botId":"missing","reminders":false}),
        json!({"botId":"mika","reminders":"false"}),
    ] {
        assert!(preferences::change(&hub, &body).is_err());
    }
    preferences::change(&hub, &json!({"botId":"mika","reminders":false})).unwrap();
    preferences::change(&hub, &json!({"idleMinutes":30})).unwrap();
    let reloaded = Browsers::load(&hub.store);
    assert_eq!(reloaded.preferences.locked().idle(), Duration::from_mins(30));
    assert!(!reloaded.reminds("mika"));
    assert!(reloaded.reminds("other"));
    assert!(!hub.store.bot("mika").unwrap().unwrap().config.browser);
    preferences::forget(&hub, "mika");
    assert_eq!(state(), json!({"idleMinutes":30,"mutedBots":[]}));
    std::fs::remove_dir_all(dir).unwrap();
}
