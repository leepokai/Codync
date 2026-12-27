use super::tools::{commands, only_looks, tools};
use super::*;

fn command(tool: &str, args: &Value) -> Vec<String> {
    commands(tool, args).unwrap().unwrap().commands.remove(0)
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
    let mut mika = json!({"id": "mika", "name": "Mika", "backend": "claude", "cwd": "/tmp", "browser": true});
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
