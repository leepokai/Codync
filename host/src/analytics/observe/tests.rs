use super::*;
use crate::store::{Device, DeviceAccount, DeviceSource, Store};
use serde_json::json;

fn temp_hub() -> (std::sync::Arc<Hub>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("codync-analytics-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    (Hub::new(store, "h".into(), identity, "t".into(), 0), dir)
}

fn props(method: &str, b: &Value) -> Option<(Event, Value)> {
    observe(&Caller::Local, method, b).map(|(e, p)| (e, Value::Object(p)))
}

#[test]
fn observed_events_carry_no_content() {
    let b = json!({"botId": "b1", "text": "secret plan", "replyTo": "e1", "attachments": ["u1", "u2"]});
    let (event, p) = props("send", &b).expect("send is tracked");
    assert_eq!(event, Event::MessageSent);
    assert_eq!(p, json!({"reply": true, "replyPart": false, "attachments": 2, "client": "local"}));
    assert!(!p.to_string().contains("secret"));
    let part = json!({"botId": "b1", "text": "why?", "replyTo": "e1", "replyPart": "the secret step"});
    let (_, p) = props("send", &part).expect("send is tracked");
    assert_eq!(p["replyPart"], true);
    assert!(!p.to_string().contains("secret"));

    let custom = json!({"name": "mine", "command": "/Users/me/bin/server"});
    let (_, p) = props("installConnector", &custom).expect("tracked");
    assert_eq!(p["connector"], "custom");
    assert!(props("history", &json!({})).is_none());
    assert!(props("memory", &json!({"botId": "b1"})).is_none(), "reading memory is not an edit");
    assert!(props("memoryFile", &json!({"name": "notes.md"})).is_none());
}

#[test]
fn handoff_and_credentials_name_a_fixed_action() {
    assert_eq!(
        props("keepConversation", &json!({})),
        Some((Event::HandoffAnswered, json!({"action": "keep", "client": "local"})))
    );
    assert_eq!(props("editHandoff", &json!({"text": "x"})).map(|(_, p)| p["action"].clone()), Some(json!("edit")));

    let login = json!({"site": "example.com", "username": "me", "password": "hunter2"});
    assert_eq!(
        props("credentialSaveLogin", &login),
        Some((Event::CredentialSaved, json!({"kind": "login", "client": "local"})))
    );
    assert_eq!(
        props("setVoiceKey", &json!({"provider": "openai", "key": "sk-1"})).map(|(_, p)| p["kind"].clone()),
        Some(json!("voice"))
    );
    assert_eq!(
        props("setAgentEnv", &json!({"backend": "codex", "vars": {"K": "v"}})).map(|(_, p)| p["kind"].clone()),
        Some(json!("agent_env"))
    );
    assert!(props("setComposioKey", &json!({"key": " "})).is_none(), "an empty key removes it");
    assert!(props("credentialSetOnePassword", &json!({"token": ""})).is_none());
}

#[test]
fn settings_routines_screen_and_devices() {
    let setting = |m: &str, b: Value| props(m, &b).map(|(e, p)| (e, p["setting"].clone(), p["on"].clone()));
    assert_eq!(
        setting("setVoiceServer", json!({"provider": "openai", "url": "http://127.0.0.1:8890"})),
        Some((Event::SettingChanged, json!("voice_server"), json!(true))),
        "never the address"
    );
    assert_eq!(
        setting("setVoiceServer", json!({"provider": "openai", "url": " "})).map(|(_, _, on)| on),
        Some(json!(false))
    );
    assert_eq!(
        setting("setCloud", json!({"enabled": true})),
        Some((Event::SettingChanged, json!("remote_access"), json!(true)))
    );
    assert_eq!(setting("setApproval", json!({"approval": "auto"})).map(|s| s.2), Some(json!(true)));
    assert_eq!(setting("setApproval", json!({"approval": "code"})).map(|s| s.2), Some(json!(false)));
    assert_eq!(
        setting("setHostAutomaticUpdates", json!({"enabled": false})).map(|s| s.1),
        Some(json!("automatic_updates"))
    );
    assert_eq!(setting("setScreenEnabled", json!({"enabled": true})).map(|s| s.1), Some(json!("remote_screen")));
    assert_eq!(
        setting("setAssistants", json!({"enabled": true})),
        Some((Event::SettingChanged, json!("cloud_assistants"), json!(true)))
    );
    assert_eq!(
        setting("setAutoOrder", json!({"enabled": true})),
        Some((Event::SettingChanged, json!("auto_order"), json!(true)))
    );
    assert_eq!(
        setting("setBotThreadStatus", json!({"enabled": false})),
        Some((Event::SettingChanged, json!("bot_thread_status"), json!(false)))
    );
    let keep = props("setThreadKeepDays", &json!({"days": 30}))
        .map(|(_, p)| (p["setting"].clone(), p["on"].clone(), p["days"].clone()));
    assert_eq!(keep, Some((json!("thread_keep_days"), json!(true), json!(30))));
    assert_eq!(setting("setThreadKeepDays", json!({"days": 0})).map(|s| s.2), Some(json!(false)));
    assert_eq!(
        props("networkJoin", &json!({"invite": "codync-network:…", "name": "laptop"})),
        Some((Event::NetworkJoined, json!({"via": "invite", "client": "local"})))
    );
    let saved = props("setCloudUrl", &json!({"url": "https://relay.example.com"}));
    assert_eq!(
        saved.as_ref().map(|(e, p)| (*e, p["setting"].clone(), p["on"].clone())),
        Some((Event::SettingChanged, json!("remote_access_url"), json!(true)))
    );
    assert!(!saved.unwrap().1.to_string().contains("relay.example.com"), "the URL is not a property");
    assert_eq!(setting("setCloudUrl", json!({"url": "  "})).map(|s| s.2), Some(json!(false)));
    assert_eq!(
        setting("setUsageOrder", json!({"ids": ["codex", "claude"]})),
        Some((Event::SettingChanged, json!("usage_order"), json!(true)))
    );

    for (method, action) in [("setLead", "picked"), ("removeLead", "removed")] {
        assert_eq!(
            props(method, &json!({"botId": "b"})),
            Some((Event::LeadChanged, json!({"action": action, "outcome": "changed", "client": "local"})))
        );
    }
    let (event, p) = props("removeLead", &json!({"botId": "b"})).expect("tracked");
    let Value::Object(p) = p else { unreachable!() };
    assert!(answered(event, p.clone(), &json!({"removed": true})).is_some());
    assert!(answered(event, p, &json!({"removed": false})).is_none(), "another bot already led");
    assert_eq!(
        props("setRoutineEnabled", &json!({"botId": "b", "id": "r", "enabled": false})),
        Some((Event::RoutineToggled, json!({"enabled": false, "client": "local"})))
    );
    let (event, p) = props("cancelFollowUp", &json!({"botId": "b", "id": "f"})).expect("tracked");
    assert_eq!((event, &p), (Event::FollowUpCancelled, &json!({"by": "user", "client": "local"})));
    let Value::Object(p) = p else { unreachable!() };
    assert!(answered(event, p.clone(), &json!({"ok": true})).is_some());
    assert!(answered(event, p, &json!({"ok": true, "gone": true})).is_none(), "it had already begun");
    assert_eq!(
        props("devServerRestart", &json!({"botId": "b", "id": "s"})),
        Some((Event::DevServerAction, json!({"action": "restart", "client": "local"})))
    );
    assert_eq!(props("screenTakeover", &json!({"on": true})).map(|(e, _)| e), Some(Event::ScreenTakenOver));
    assert!(props("screenTakeover", &json!({"on": false})).is_none(), "handing it back");
    assert_eq!(props("pairing", &json!({})), Some((Event::PairingCodeCreated, json!({"client": "local"}))));
    assert_eq!(
        props("decideAccessRequest", &json!({"requestId": "req_1", "approve": false})).map(|(e, _)| e),
        Some(Event::AccessRequestDenied)
    );
    assert!(
        props("decideAccessRequest", &json!({"requestId": "req_1", "approve": true})).is_none(),
        "approval is device_paired"
    );
    assert_eq!(props("revokeDevice", &json!({"key": "k"})), Some((Event::DeviceRevoked, json!({"client": "local"}))));
}

/// An update refused for work it would cut off says what kind, never whose, and whether this computer keeps its bots'
/// work through a restart (there, a refusal for a bot was #1317).
#[test]
fn a_refused_host_update_says_what_it_would_cut_off() {
    let (event, p) = observe(&Caller::Local, "installHostUpdate", &json!({"force": true})).expect("tracked");
    assert_eq!((event, &p["keeps_work"]), (Event::HostUpdateInstalled, &json!(false)));
    let bot = crate::hub::cut_off::CutOff::Work("Mika".into()).refusal();
    let (event, p) = failed(event, p, &bot).expect("reported");
    assert_eq!(
        (event, &p["outcome"], &p["error"]),
        (Event::HostUpdateInstalled, &json!("failed"), &json!("bot_working"))
    );
    assert!(!Value::Object(p).to_string().contains("Mika"));
}

#[test]
fn a_saved_routine_reports_whether_it_has_a_folder_of_its_own_kept_or_set() {
    // A phone leaves `folder` out when it didn't change it: the saved routine tells.
    let (event, p) = observe(&Caller::Local, "saveRoutine", &json!({"name": "Digest"})).expect("tracked");
    let folder = |answer: Value| answered(event, p.clone(), &answer).expect("reported")["folder"].clone();
    assert_eq!(folder(json!({"routine": {"folder": "/work/site"}})), true);
    assert_eq!(folder(json!({"routine": {"folder": null}})), false);
}

#[test]
fn a_connector_edit_reports_how_it_ended_and_nothing_it_changed() {
    use crate::market::connector_update::EditFailure;
    let edit = json!({"id": "mine", "command": "/Users/me/bin/server", "env": {"API_KEY": "secret"}});
    let (event, p) = observe(&Caller::Local, "updateConnector", &edit).expect("tracked");
    assert_eq!(event, Event::ConnectorUpdated);
    let saved = |answer: Value| Value::Object(answered(event, p.clone(), &answer).expect("reported"));
    let checked = json!({"connector": {"id": "mine"}, "verify": {"status": "ready"}});
    assert_eq!(saved(checked), json!({"client": "local", "outcome": "ready"}));
    let unchecked = json!({"connector": {"id": "mine"}, "verify": null});
    assert_eq!(saved(unchecked), json!({"client": "local", "outcome": "saved"}));

    let refused = |error: anyhow::Error| {
        let (event, p) = failed(event, p.clone(), &error).expect("reported");
        assert_eq!(event, Event::ConnectorUpdated);
        Value::Object(p)
    };
    for (failure, category) in [
        (EditFailure::Invalid, "invalid"),
        (EditFailure::Refused, "refused"),
        (EditFailure::WontStart, "wont_start"),
        (EditFailure::Conflict, "conflict"),
    ] {
        let reported = refused(failure.error("/Users/me/bin/server won't start"));
        assert_eq!(reported, json!({"client": "local", "outcome": "failed", "error": category}));
    }
    let locked = refused(anyhow::anyhow!("the vault is locked"));
    assert_eq!(locked, json!({"client": "local", "outcome": "failed", "error": "other"}));

    let (event, p) = observe(&Caller::Local, "removeLoginProfile", &json!({"loginProfile": "a1"})).unwrap();
    let (_, other) = failed(event, p, &anyhow::anyhow!("removing /Users/me/slot")).expect("reported");
    assert_eq!(other["error"], "other", "never the error's own words");
}

#[test]
fn a_bot_export_reports_its_counts_or_that_it_failed_never_the_path() {
    let (event, p) = observe(&Caller::Local, "exportBots", &json!({"path": "/Users/me/bots.zip"})).expect("tracked");
    assert_eq!(event, Event::BotsExported);
    let answer = json!({"path": "/Users/me/bots.zip", "bots": 3, "groups": 1, "warnings": []});
    let done = answered(event, p.clone(), &answer).expect("reported");
    assert_eq!(Value::Object(done), json!({"client": "local", "bots": 3, "groups": 1}));
    let (event, p) = failed(event, p, &anyhow::anyhow!("there are no bots to export")).expect("reported");
    assert_eq!(event, Event::BotsExported);
    assert_eq!(Value::Object(p), json!({"client": "local", "outcome": "failed", "error": "other"}));
}

#[test]
fn a_failed_connector_install_has_its_own_event_and_category() {
    let (event, p) = props("installConnector", &json!({"registryName": "io.github.github/github-mcp-server"})).unwrap();
    let p = p.as_object().expect("properties").clone();
    let reported = |error: anyhow::Error| failed(event, p.clone(), &error).map(|(e, p)| (e, Value::Object(p)));
    let expected = |error: &str| {
        let p = json!({"client": "local", "connector": "io.github.github/github-mcp-server", "error": error});
        Some((Event::ConnectorInstallFailed, p))
    };
    assert_eq!(reported(crate::market::InstallRefused::UNDESCRIBED_PART.into()), expected("undescribed_argument"));
    assert_eq!(reported(anyhow::anyhow!("token is required")), expected("other"));
    // Connect again that rebuilt an install left with its `{name}` parts unfilled says so.
    let outcome = |answer: Value| answered(event, p.clone(), &answer).map(|p| p.get("outcome").cloned());
    assert_eq!(outcome(json!({"connector": {"id": "github"}})), Some(None));
    assert_eq!(outcome(json!({"connector": {"id": "github", "rebuilt": true}})), Some(Some(json!("rebuilt"))));
    // A Composio connection is polled until it's active: its errors aren't failed installs.
    let (event, p) = observe(&Caller::Local, "composioConnection", &json!({})).expect("tracked");
    assert_eq!(failed(event, p, &anyhow::anyhow!("not yet")), None);
}

#[test]
fn a_connector_sign_in_that_ends_names_why_and_nothing_else_is_reported() {
    let (event, p) = observe(&Caller::Local, "connectorTarget", &json!({"id": "composio"})).expect("tracked");
    // Asked before every message: a working sign-in reports nothing.
    assert_eq!(answered(event, p.clone(), &json!({"url": "https://connect.composio.dev/mcp"})), None);
    assert_eq!(failed(event, p.clone(), &anyhow::anyhow!("Couldn't renew the sign-in")), None);
    let ended = crate::market::oauth::SignInEnded {
        reason: crate::market::oauth::Ended::NoRefreshToken,
        connector: "io.github.ComposioHQ/composio".into(),
        message: "Sign in to Composio in Extensions first.".into(),
    };
    let (event, p) = failed(event, p, &ended.into()).expect("reported");
    assert_eq!(event, Event::ConnectorSignInEnded);
    let expected =
        json!({"client": "local", "connector": "io.github.ComposioHQ/composio", "reason": "no_refresh_token"});
    assert_eq!(Value::Object(p), expected);
}

#[test]
fn a_connector_health_change_is_reported_only_when_it_is_one() {
    let (event, p) = observe(&Caller::Local, "connectorHealth", &json!({"id": "x", "state": "ok"})).expect("tracked");
    assert_eq!(answered(event, p.clone(), &json!({"changed": false, "state": "ok"})), None);
    let answer = json!({"changed": true, "from": null, "state": "rejected", "status": 401, "connector": "custom"});
    let p = answered(event, p, &answer).expect("reported");
    let expected = json!({"client": "local", "state": "rejected", "from": null, "status": 401, "connector": "custom"});
    assert_eq!((event, Value::Object(p)), (Event::ConnectorHealthChanged, expected));
}

#[test]
fn a_connector_page_reports_fixed_names_only() {
    let (event, p) = observe(&Caller::Local, "connectorDetails", &json!({"id": "posthog"})).expect("tracked");
    let answer = json!({"source": "remote", "signIn": "key", "needsReconnect": true, "error": "x",
                        "url": "https://mcp.example.com/mcp", "tools": [{"name": "secret_tool"}]});
    let p = answered(event, p, &answer).expect("reported");
    let expected =
        json!({"client": "local", "source": "remote", "signIn": "key", "needsReconnect": true, "tools": false});
    assert_eq!((event, Value::Object(p)), (Event::ConnectorDetailsOpened, expected));
}

#[test]
fn connectors_skills_and_agents() {
    assert_eq!(
        props("removeConnector", &json!({"id": "github"})),
        Some((Event::ConnectorRemoved, json!({"client": "local"})))
    );
    assert_eq!(props("removeSkill", &json!({"id": "s"})).map(|(e, _)| e), Some(Event::SkillRemoved));
    let written =
        |arguments: Value| props("chatCall", &json!({"botId": "b", "name": "save_skill", "arguments": arguments}));
    assert_eq!(
        written(json!({"name": "Deploy", "instructions": "never sent"})),
        Some((Event::SkillWritten, json!({"change": "new", "client": "local"})))
    );
    assert_eq!(written(json!({"id": "deploy"})).map(|(_, p)| p["change"].clone()), Some(json!("update")));
    assert_eq!(props("chatCall", &json!({"name": "send_message"})), None, "other chat tools aren't events");
    let sent =
        |arguments: Value| props("chatCall", &json!({"botId": "b", "name": "send_file", "arguments": arguments}));
    assert_eq!(
        sent(json!({"path": "/secret/note.m4a", "text": "never sent"})),
        Some((Event::VoiceNoteSent, json!({"client": "local"})))
    );
    assert_eq!(sent(json!({"path": "report.pdf"})), None, "a file card isn't a voice note");
    let quoting =
        |name: &str, arguments: Value| props("chatCall", &json!({"botId": "b", "name": name, "arguments": arguments}));
    assert_eq!(
        quoting("send_message", json!({"to":"user","text":"secret","quote":"e1"})),
        Some((Event::BotQuoted, json!({"tool": "message", "client": "local"})))
    );
    let file = quoting("send_file", json!({"path": "/secret/report.pdf", "reply_to": "e1"}));
    assert_eq!(file.map(|(_, p)| p["tool"].clone()), Some(json!("file")));
    let (event, p) =
        observe(&Caller::Local, "chatCall", &json!({"name": "send_message", "arguments": {"to":"user","quote": "e1"}}))
            .expect("a quote is tracked");
    let outcome = |answer: Value| answered(event, p.clone(), &answer).map(|p| p["outcome"].clone());
    assert_eq!(outcome(json!({"sent": true})), Some(json!("quoted")));
    assert_eq!(outcome(json!({"sent": true, "warning": "x"})), Some(json!("unquoted")));
    let published = |arguments: Value| {
        observe(&Caller::Local, "chatCall", &json!({"botId": "b", "name": "publish_artifact", "arguments": arguments}))
            .expect("a publish is tracked")
    };
    let (event, p) = published(json!({"path": "/secret/report.html", "title": "Salaries"}));
    let p = answered(event, p, &json!({"published": true})).expect("published");
    assert_eq!(
        (event, Value::Object(p)),
        (Event::ArtifactPublished, json!({"change": "new", "card": true, "quiet": false, "client": "local"}))
    );
    let (event, p) = published(json!({"path": "r.html", "artifact": "a1"}));
    let p = answered(event, p, &json!({"published": true, "card": "not posted"})).expect("published");
    assert_eq!(
        (p["change"].clone(), p["card"].clone()),
        (json!("update"), json!(false)),
        "a bot request's has no card"
    );
    let (event, p) = published(json!({"path": "r.html", "artifact": "a1", "notify": false}));
    let p = answered(event, p, &json!({"published": true, "quiet": true})).expect("published");
    assert_eq!((p["card"].clone(), p["quiet"].clone()), (json!(false), json!(true)), "a quiet update posts no card");
    let (event, p) = published(json!({"path": "r.html", "artifact": "a1"}));
    let unknown = crate::analytics::Refused::error("unknown_artifact", "no artifact a1");
    let (event, p) = failed(event, p, &unknown).expect("a failed publish is reported");
    assert_eq!(
        (event, p["outcome"].clone(), p["error"].clone()),
        (Event::ArtifactPublished, json!("failed"), json!("unknown_artifact"))
    );
    let (_, p) = failed(event, Map::new(), &anyhow::anyhow!("/secret/r.html: denied")).expect("reported");
    assert_eq!(p["error"], "other", "never the message");
    assert_eq!(props("connectorSignIn", &json!({"id": "c"})).map(|(e, _)| e), Some(Event::ConnectorSigninStarted));
    assert_eq!(
        props("botTerminal", &json!({"botId": "b"})),
        Some((Event::BotTerminalOpened, json!({"client": "local"})))
    );
    let setup = props("agentSetup", &json!({"backend": "claude-acp", "step": "install"}));
    assert_eq!(setup, Some((Event::AgentSetupStarted, json!({"agent": "claude-acp", "client": "local"}))));
    assert_eq!(props("agentSetup", &json!({"step": "node"})).map(|(_, p)| p), Some(json!({"client": "local"})));
    let sign_in = json!({"backend": "codex", "step": "login", "loginMode": "browser"});
    assert_eq!(props("agentSetup", &sign_in).expect("reported").1["loginMode"], "browser");
    let phone = Caller::Device { key: "k".into(), scopes: vec![] };
    let (_, p) = observe(&phone, "agentSetup", &sign_in).expect("reported");
    assert_eq!(p["loginMode"], "device", "a phone can't finish in the computer's browser");
    let signed = props("agentAuthenticate", &json!({"backend": "codex", "method": "chatgpt"}));
    assert_eq!(signed, Some((Event::AgentSignedIn, json!({"agent": "codex", "client": "local"}))));
    assert_eq!(props("agentAuth", &json!({"backend": "codex"})), None, "a check of the computer's own login");
    let (event, p) = observe(&Caller::Local, "agentAuth", &json!({"backend": "codex", "loginProfile": "a1"})).unwrap();
    assert_eq!(event, Event::AgentSignedIn);
    assert!(answered(event, p.clone(), &json!({"signedIn": false})).is_none(), "still signed out");
    let p = answered(event, p, &json!({"signedIn": true})).expect("signed in");
    assert_eq!(Value::Object(p), json!({"agent": "codex", "loginProfile": true, "client": "local"}));
    let added = props("addLoginProfile", &json!({"backend": "claude"}));
    assert_eq!(
        added,
        Some((
            Event::LoginProfileChanged,
            json!({"action": "add", "agent": "claude", "kind": "account", "client": "local"})
        ))
    );
    let keys = props(
        "setLoginProfileKeys",
        &json!({"loginProfile": "a1", "vars": {"MY_KEY": "secret"}, "import": ["A", "B"]}),
    );
    let counted = json!({"action": "keys", "typed": 1, "imported": 2, "client": "local"});
    assert_eq!(keys, Some((Event::LoginProfileChanged, counted)), "counts, never a name or a value");
    let renamed = props("renameLoginProfile", &json!({"backend": "claude", "loginProfile": "a1", "name": "Work"}));
    let named = json!({"action": "rename", "agent": "claude", "client": "local"});
    assert_eq!(renamed, Some((Event::LoginProfileChanged, named)), "never the name");
    let removed = props("removeLoginProfile", &json!({"loginProfile": "a1"})).map(|(_, p)| p);
    assert_eq!(removed, Some(json!({"action": "remove", "client": "local"})), "never the login profile");

    let (event, p) = observe(&Caller::Local, "importConnectors", &json!({"config": "{\"secret\": 1}"})).unwrap();
    let p = answered(event, p, &json!({"items": [{"id": "a"}, {"id": "b"}]})).expect("an import");
    assert_eq!(Value::Object(p), json!({"count": 2, "client": "local"}));

    let (event, p) = observe(&Caller::Local, "composioConnection", &json!({"id": "ca_1"})).unwrap();
    assert!(answered(event, p.clone(), &json!({"status": "initiated"})).is_none(), "still signing in");
    let p = answered(event, p, &json!({"status": "active", "toolkit": "gmail"})).expect("connected");
    assert_eq!(
        (event, Value::Object(p)),
        (Event::ConnectorInstalled, json!({"connector": "composio", "client": "local"}))
    );
}

#[test]
fn decision_events_are_reported_only_by_the_actor_after_delivery() {
    assert_eq!(
        props(
            "chatCall",
            &json!({"botId": "b", "name": "request_decision", "arguments": {
            "question": "Ship now or wait?", "options": ["Ship", "Wait"], "recommended": "Wait" }})
        ),
        None,
        "API entry is not card publication"
    );
    assert_eq!(props("chatCall", &json!({"name": "request_decision"})).map(|(_, p)| p["options"].clone()), None);
    assert_eq!(props("respondDecision", &json!({"entryId": "e", "option": "Ship"})), None);
}

#[test]
fn a_bot_edit_names_the_settings_it_changes() {
    let stored: BotConfig = serde_json::from_value(
        json!({"id": "b1", "name": "Ada", "backend": "codex", "cwd": "/nowhere", "model": "gpt-5"}),
    )
    .unwrap();
    let patch = json!({"id": "b1", "name": "Ada", "model": "gpt-6", "pinned": true, "harnessMemory": null, "agentMessaging": null,
        "sharedMemory": true, "secret": "x", "createdAt": 5});
    assert!(stored.harness_mcp);
    assert_eq!(changed_fields(&stored, &json!({"harnessMcp": false})), ["harnessMcp"]);
    assert_eq!(changed_fields(&stored, &patch), ["model", "pinned", "sharedMemory"]);
    assert_eq!(changed_fields(&stored, &json!({"id": "b1", "name": "Ada"})), Vec::<String>::new());

    // Clients send `""` for the bot's own workspace, which the store keeps as its path.
    let own = crate::agent::workspace::path("b1").to_string_lossy().into_owned();
    let stored: BotConfig =
        serde_json::from_value(json!({"id": "b1", "name": "Ada", "backend": "codex", "cwd": own})).unwrap();
    assert_eq!(changed_fields(&stored, &json!({"id": "b1", "cwd": "", "fastMode": true})), ["fastMode"]);
    assert_eq!(changed_fields(&stored, &json!({"id": "b1", "cwd": "/nowhere"})), ["cwd"]);
}

#[test]
fn a_computer_rename_reports_without_the_name() {
    assert_eq!(
        props("setComputerName", &json!({"name": "Work Mac"})),
        Some((Event::ComputerRenamed, json!({"removed": false, "outcome": "renamed", "client": "local"})))
    );
    let (event, p) = observe(&Caller::Local, "setComputerName", &json!({"name": " "})).unwrap();
    assert_eq!(p["removed"], true);
    let failed = failed(event, p, &anyhow::anyhow!("A cloud computer is renamed in Codync Cloud."));
    assert_eq!(
        failed.map(|(_, p)| (p["outcome"].clone(), p["error"].clone())),
        Some((json!("failed"), json!("other")))
    );
}

#[test]
fn registered_file_reviews_report_outcomes_without_file_contents_or_identifiers() {
    for (method, outcome) in [("previewWorkflowFile", "preview"), ("approveWorkflowFile", "approved")] {
        let body = json!({"id":"private","digest":"secret","baseRevision":2});
        let (event, p) = observe(&Caller::Local, method, &body).unwrap();
        assert_eq!(event, Event::WorkflowFileReviewed);
        assert_eq!(json!(p), json!({"client":"local","outcome":outcome}));
        let error = anyhow::anyhow!("private path");
        let (event, p) = failed(event, p, &error).unwrap();
        assert_eq!(event, Event::WorkflowFileReviewed);
        assert_eq!(json!(p), json!({"client":"local","outcome":"failed","error":"other"}));
    }
}

#[test]
fn workflow_activity_open_excludes_refresh_and_private_content() {
    let method = "workflowStepEntries";
    assert!(observe(&Caller::Local, method, &json!({"stepId":"private"})).is_none());
    let (event, p) = observe(&Caller::Local, method, &json!({"stepId":"private","opened":true})).unwrap();
    assert_eq!(event, Event::WorkflowActivityOpened);
    assert_eq!(json!(p), json!({"client":"local","outcome":"loaded"}));
    let error = crate::analytics::Refused::error("budget", "private reason");
    let (_, p) = failed(event, p, &error).unwrap();
    assert_eq!(json!(p), json!({"client":"local","outcome":"failed","error":"budget"}));
}

#[test]
fn workflow_step_retries_report_the_outcome_without_the_step_or_error_text() {
    let (event, p) = observe(&Caller::Local, "retryWorkflowStep", &json!({"stepId": "private"})).unwrap();
    assert_eq!(event, Event::WorkflowStepRetried);
    assert_eq!(json!(p), json!({"client":"local","outcome":"accepted"}));
    let error = crate::analytics::Refused::error("budget", "private reason");
    let (event, p) = failed(event, p, &error).unwrap();
    assert_eq!(event, Event::WorkflowStepRetried);
    assert_eq!(json!(p), json!({"client":"local","outcome":"failed","error":"budget"}));
}

#[test]
fn sections_count_without_their_names() {
    assert_eq!(
        props("renameSection", &json!({"from": "Work", "to": "Play"})),
        Some((Event::SectionRenamed, json!({"removed": false, "client": "local"})))
    );
    let removed = props("renameSection", &json!({"from": "Work", "to": null}));
    assert_eq!(removed.map(|(_, p)| p["removed"].clone()), Some(json!(true)));

    let stored: BotConfig = serde_json::from_value(
        json!({"id": "b1", "name": "Ada", "backend": "codex", "cwd": "/nowhere", "section": "Work"}),
    )
    .unwrap();
    assert_eq!(changed_fields(&stored, &json!({"id": "b1", "section": null})), ["section"]);
    assert_eq!(changed_fields(&stored, &json!({"id": "b1", "section": "Work"})), Vec::<String>::new());
}

#[test]
fn a_permission_answer_names_the_kind_picked() {
    let card = json!({"title": "rm -rf", "options": [
        {"optionId": "a", "name": "Allow", "kind": "allow_once"},
        {"optionId": "r", "name": "Always reject", "kind": "reject_always"},
        {"optionId": "x", "name": "Odd", "kind": "something_new"}]});
    assert_eq!(choice(Some(&card), &json!("a")), "allow_once");
    assert_eq!(choice(Some(&card), &json!("r")), "reject_always");
    assert_eq!(choice(Some(&card), &json!("x")), "other");
    assert_eq!(choice(Some(&card), &Value::Null), "other");
    assert_eq!(choice(None, &json!("a")), "other");
}

#[tokio::test]
async fn a_resent_message_counts_once_and_names_its_agent() {
    let (hub, dir) = temp_hub();
    let cfg = serde_json::from_value(json!({"id": "b1", "name": "b", "backend": "codex", "cwd": "/nowhere"})).unwrap();
    hub.store.save_bot(&cfg).unwrap();
    let send = json!({"botId": "b1", "text": "hi", "clientNonce": "n1"});

    let (_, p) = observe_call(&hub, &Caller::Local, "send", &send).expect("a new message is tracked");
    assert_eq!((p["agent"].as_str(), p["kind"].as_str()), (Some("codex"), Some("bot")));
    let lane = crate::store::Lane::main("b1");
    hub.store
        .insert_entry(&lane, crate::store::EntryKind::User, 1, &json!({"text": "hi", "clientNonce": "n1"}))
        .unwrap();
    assert!(observe_call(&hub, &Caller::Local, "send", &send).is_none(), "a replay is the same message");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn a_published_artifact_names_the_chat_it_came_from() {
    let (hub, dir) = temp_hub();
    for (id, thread_of) in [("b1", None), ("groupchat-g.b1", Some("b1")), ("thread-1", Some("b1"))] {
        let cfg = json!({"id": id, "name": "b", "backend": "codex", "cwd": "/nowhere", "threadOf": thread_of});
        hub.store.save_bot(&serde_json::from_value(cfg).unwrap()).unwrap();
    }
    let source = |chat: &str| {
        let call = json!({"botId": chat, "name": "publish_artifact", "arguments": {"path": "r.html", "title": "R"}});
        let (event, p) = observe_call(&hub, &Caller::Local, "chatCall", &call).expect("a publish is tracked");
        assert_eq!(event, Event::ArtifactPublished);
        p["source"].clone()
    };
    assert_eq!(source("b1"), "chat");
    assert_eq!(source("groupchat-g.b1"), "group");
    assert_eq!(source("thread-1"), "thread");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn store_lookups_add_fields_choice_and_platform() {
    let (hub, dir) = temp_hub();
    let cfg = serde_json::from_value(json!({"id": "b1", "name": "b", "backend": "codex", "cwd": "/nowhere"})).unwrap();
    hub.store.save_bot(&cfg).unwrap();
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "mode": "plan"})).unwrap();
    assert_eq!(p["fields"], json!(["mode"]));
    assert!(p.get("turbo").is_none());
    // Only Antigravity's mode that never asks is Turbo, its official launch flag; another agent's is its own mode.
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "mode": "bypassPermissions"})).unwrap();
    assert!(p.get("turbo").is_none(), "Codex's mode isn't Turbo");
    let agy =
        serde_json::from_value(json!({"id": "b2", "name": "a", "backend": "antigravity", "cwd": "/nowhere"})).unwrap();
    hub.store.save_bot(&agy).unwrap();
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b2", "mode": "bypassPermissions"})).unwrap();
    assert_eq!((&p["fields"], &p["turbo"]), (&json!(["mode"]), &json!(true)));
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b2", "threadMode": "bypassPermissions"}))
            .unwrap();
    assert_eq!((&p["fields"], &p["threadTurbo"]), (&json!(["threadMode"]), &json!(true)));
    let create = json!({"backend": "antigravity", "mode": "bypassPermissions"});
    let (_, p) = observe_call(&hub, &Caller::Local, "createBot", &create).unwrap();
    assert_eq!(p["turbo"], json!(true));
    let (_, p) =
        observe_call(&hub, &Caller::Local, "setThreadOptions", &json!({"botId": "b1", "taskId": "t1", "mode": "plan"}))
            .unwrap();
    assert_eq!(p["mode"], json!("plan"));
    assert!(p.get("compaction").is_none());
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "compaction": 120_000})).unwrap();
    assert_eq!((&p["fields"], &p["compaction"]), (&json!(["compaction"]), &json!("tokens")), "the kind, not the size");
    // The apps send the whole form: an unchanged threshold in it isn't a pick.
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "name": "c", "compaction": "off"}))
            .unwrap();
    assert_eq!(p["fields"], json!(["name"]));
    assert!(p.get("compaction").is_none());
    // The worktree mode picked, by its name or an older app's switch.
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "worktreeMode": "always"})).unwrap();
    assert_eq!((&p["fields"], &p["worktreeMode"]), (&json!(["worktreeMode"]), &json!("always")));
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "threadWorktrees": false})).unwrap();
    assert_eq!((&p["fields"], &p["worktreeMode"]), (&json!(["worktreeMode"]), &json!("off")));
    // Threads at once: the count picked, or no limit.
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "maxThreads": 5})).unwrap();
    assert_eq!((&p["fields"], &p["maxThreads"]), (&json!(["maxThreads"]), &json!(5)));
    let numbered = serde_json::from_value(
        json!({"id": "b1", "name": "c", "backend": "codex", "cwd": "/nowhere", "maxThreads": 5, "mode": "plan"}),
    )
    .unwrap();
    hub.store.save_bot(&numbered).unwrap();
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "maxThreads": null})).unwrap();
    assert_eq!(p["maxThreads"], json!("unlimited"));
    // Memory settings: the switches turned, dreaming's pace, its agent and model rule.
    let (_, p) = observe_call(
        &hub,
        &Caller::Local,
        "updateBot",
        &json!({"id": "b1", "rememberPerson": false,
        "codyncMemory": false, "dreamIdleMinutes": 5, "dreamBatch": 40, "dreamModelRule": "perAgent",
        "dreamModels": {"claude": "sonnet"}}),
    )
    .unwrap();
    assert_eq!((p.get("rememberPerson"), p.get("codyncMemory")), (Some(&json!(false)), Some(&json!(false))));
    assert_eq!(
        (p.get("dreamIdleMinutes"), p.get("dreamBatch"), p.get("dreamModelRule"), p.get("dreamModels")),
        (Some(&json!(5)), Some(&json!(40)), Some(&json!("perAgent")), Some(&json!(["claude"])))
    );
    let fixed = json!({"id": "b1", "dreamAgent": {"backend": "codex", "loginProfile": null, "model": "gpt-6-luna"}});
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &fixed).unwrap();
    assert_eq!(p.get("dreamAgent"), Some(&json!("codex")));
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "dreamAgent": null})).unwrap();
    assert!(p.get("dreamAgent").is_none(), "following the bot already");
    // *Compact while idle* turned off (on by default), *Keep the cache warm* already off.
    let cache = json!({"id": "b1", "idleCompaction": false, "cacheWarming": false});
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &cache).unwrap();
    assert_eq!(p["idleCompaction"], json!(false));
    assert!(p.get("cacheWarming").is_none(), "off already");
    // Its time and size: the numbers picked, or the recommended ones again.
    let own = json!({"id": "b1", "idleCompaction": true, "idleCompactionAfter": 120, "idleCompactionSize": 150_000});
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &own).unwrap();
    assert_eq!((&p["idleCompactionAfter"], &p["idleCompactionSize"]), (&json!(120), &json!(150_000)));
    let mut saved = hub.store.bot("b1").unwrap().unwrap().config;
    (saved.idle_compaction_after, saved.idle_compaction_size) = (Some(120), None);
    hub.store.save_bot(&saved).unwrap();
    let recommended = json!({"id": "b1", "idleCompactionAfter": null, "idleCompactionSize": null});
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &recommended).unwrap();
    assert_eq!(p["idleCompactionAfter"], json!("recommended"));
    assert!(p.get("idleCompactionSize").is_none(), "recommended already");
    // Slow down near usage limit turned on; the apps' whole form with it unchanged says nothing of it.
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "slowNearLimit": true})).unwrap();
    assert_eq!(p["slowNearLimit"], json!(true));
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "slowNearLimit": false})).unwrap();
    assert!(p.get("slowNearLimit").is_none(), "off already");
    let (_, p) = observe_call(
        &hub,
        &Caller::Local,
        "updateBot",
        &json!({"id": "b1", "pauseNearLimit": true, "pauseNearLimitPercent": 80}),
    )
    .unwrap();
    assert_eq!((&p["pauseNearLimit"], &p["pauseNearLimitPercent"]), (&json!(true), &json!(80)));
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "slowNearLimitPercent": 75})).unwrap();
    assert!(p.get("slowNearLimitPercent").is_none(), "75 already");
    let limits = json!({"waitingTasks": {"on": true, "at": 20}, "groupRounds": {"on": false, "at": 5}, "newer": {}});
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "limits": limits})).unwrap();
    assert_eq!((&p["waitingTasks"], &p["groupRoundsAt"]), (&json!(true), &json!(5)));
    assert!(p.get("waitingTasksAt").is_none() && p.get("groupRounds").is_none(), "unchanged: 20, off");
    // #786: a save that clears the bot's own command on the agent it keeps.
    let mut cfg = hub.store.bot("b1").unwrap().unwrap().config;
    cfg.command = Some("/opt/codex --profile work".into());
    hub.store.save_bot(&cfg).unwrap();
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "backend": "codex", "command": null}))
            .unwrap();
    assert_eq!(p["ownCommandCleared"], json!(true));
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "backend": "claude", "command": null}))
            .unwrap();
    assert!(p.get("ownCommandCleared").is_none(), "another agent");
    let (_, p) = observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "name": "d"})).unwrap();
    assert!(p.get("ownCommandCleared").is_none(), "left out");
    cfg.backend = "custom".into();
    hub.store.save_bot(&cfg).unwrap();
    let (_, p) =
        observe_call(&hub, &Caller::Local, "updateBot", &json!({"id": "b1", "backend": "custom", "command": null}))
            .unwrap();
    assert!(p.get("ownCommandCleared").is_none(), "a custom agent's command cleared on purpose");
    let wakes = json!({"on": true, "at": 6});
    let (e, p) = observe_call(&hub, &Caller::Local, "setSessionWakes", &wakes).unwrap();
    assert_eq!(
        (e, &p["setting"], &p["on"], &p["at"]),
        (Event::SettingChanged, &json!("session_wakes"), &json!(true), &json!(6))
    );

    let card = json!({"status": "pending", "options": [{"optionId": "o1", "name": "Allow", "kind": "allow_always"}]});
    let e =
        hub.store.insert_entry(&crate::store::Lane::main("b1"), crate::store::EntryKind::Permission, 1, &card).unwrap();
    let answer = json!({"entryId": e.id, "optionId": "o1"});

    let phone = Caller::Device { key: "k1".into(), scopes: vec![] };
    hub.store
        .put_device(&Device {
            key: "k1".into(),
            name: "Kevin's phone".into(),
            platform: "android".into(),
            source: DeviceSource::Local,
            grant_id: None,
            scopes: vec![],
            lease_until: None,
            created_at: 0,
            last_seen_at: None,
            account: DeviceAccount::Unrecorded,
        })
        .unwrap();
    let (event, p) = observe_call(&hub, &phone, "respondPermission", &answer).unwrap();
    assert_eq!(
        (event, Value::Object(p)),
        (Event::PermissionAnswered, json!({"choice": "allow_always", "client": "remote", "platform": "android"}))
    );
    let stranger = Caller::Device { key: "gone".into(), scopes: vec![] };
    let (_, p) = observe_call(&hub, &stranger, "stop", &json!({"botId": "b1"})).unwrap();
    assert_eq!(p["platform"], "other");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failed_network_call_reports_what_it_was_and_others_nothing() {
    let failed_call = |method: &str, b: &Value| {
        let (event, p) = observe(&Caller::Local, method, b)?;
        failed(event, p, &anyhow::anyhow!("refused")).map(|(e, p)| (e, Value::Object(p)))
    };
    assert_eq!(
        failed_call("networkJoin", &json!({"invite": "codync-network:…", "name": "laptop"})),
        Some((Event::NetworkFailed, json!({"via": "invite", "client": "local", "stage": "action"})))
    );
    assert_eq!(
        failed_call("networkRemove", &json!({"computer": "desk"})),
        Some((Event::NetworkFailed, json!({"action": "remove", "client": "local", "stage": "action"})))
    );
    assert_eq!(
        failed_call("networkInviteCloud", &json!({"computer": "c", "boxKey": "k"})),
        Some((Event::NetworkFailed, json!({"action": "invite_cloud", "client": "local", "stage": "action"})))
    );
    assert_eq!(
        failed_call("removeLead", &json!({"botId": "b"})),
        Some((
            Event::LeadChanged,
            json!({"action": "removed", "client": "local", "outcome": "failed", "error": "other"})
        ))
    );
    assert_eq!(failed_call("setRoutineEnabled", &json!({"botId": "b", "id": "r", "enabled": false})), None);
    assert_eq!(failed_call("setCloudUrl", &json!({"url": "https://relay.example.com"})), None);
}

#[test]
fn a_voice_server_that_wasnt_saved_reports_why_never_what_it_said() {
    let (event, p) =
        observe(&Caller::Local, "setVoiceServer", &json!({"provider": "openai", "url": "http://x"})).unwrap();
    let refused = crate::analytics::Refused::error("unreachable", "Can't reach your server.");
    let reported = |error: &anyhow::Error| failed(event, p.clone(), error).map(|(e, p)| (e, Value::Object(p)));
    let with = |category: &str| {
        let props =
            json!({"setting": "voice_server", "on": true, "client": "local", "outcome": "failed", "error": category});
        Some((Event::SettingChanged, props))
    };
    assert_eq!(reported(&refused), with("unreachable"));
    assert_eq!(reported(&anyhow::anyhow!("the vault is locked")), with("other"));
}

#[test]
fn a_failed_voice_request_reports_its_provider_and_why_never_what_was_said() {
    let b =
        json!({"provider": "gemini", "model": "gemini-x", "voice": "Kore", "text": "secret plan", "audio": "UklGRg"});
    let error = crate::analytics::Refused::error("timeout", "secret plan");
    for (method, kind) in [("voiceTranscribe", "transcription"), ("voiceSpeak", "speech")] {
        let (event, p) = observe(&Caller::Local, method, &b).expect("observed");
        assert_eq!(answered(event, p.clone(), &json!({"text": "secret plan"})), None, "a success reports nothing");
        let (event, p) = failed(event, p, &error).expect("reported");
        let props =
            json!({"provider": "gemini", "kind": kind, "client": "local", "outcome": "failed", "error": "timeout"});
        assert_eq!((event.name(), Value::Object(p)), ("voice_request_failed", props));
    }
    assert!(observe(&Caller::Local, "voiceSpeak", &json!({"provider": "secret plan"})).is_none());
}

#[test]
fn a_team_change_names_the_settings_it_passes_never_their_values() {
    let arguments = json!({"botId": "b2", "name": "Secret", "modelOptions": {"effort": "low"}, "made_up": 1});
    let b = json!({"botId": "b1", "name": "update_bot", "arguments": arguments});
    assert_eq!(
        props("manageCall", &b),
        Some((Event::TeamManaged, json!({"tool": "update", "fields": ["modelOptions", "name"], "client": "local"})))
    );
    assert_eq!(props("manageCall", &json!({"name": "list_team", "arguments": {}})), None, "a read");
}

#[test]
fn a_refused_team_change_reports_why_never_what_it_said() {
    let b = json!({"name": "create_bot", "arguments": {"name": "Scout"}});
    let (event, p) = observe(&Caller::Local, "manageCall", &b).unwrap();
    let reported = |error: &anyhow::Error| failed(event, p.clone(), error).map(|(_, p)| p["error"].clone());
    let denied = crate::chat::manage::Refused::error("denied", "the user didn't allow this change");
    assert_eq!(reported(&denied), Some(json!("denied")));
    assert_eq!(reported(&anyhow::anyhow!("nothing to change")), Some(json!("other")));
}

#[test]
fn a_threads_model_switch_reports_its_shape_never_the_model() {
    let b = json!({"botId": "b1", "taskId": "t1", "model": {"id": "secret-model", "options": {"effort": "high"}}});
    let (event, p) = observe(&Caller::Local, "setThreadModel", &b).expect("tracked");
    assert_eq!(event, Event::ThreadModelSwitched);
    let answer = json!({"agentChanged": true, "loginChanged": true, "onFallback": "left"});
    let switched = Value::Object(answered(event, p.clone(), &answer).expect("reported"));
    let shape = json!({"client": "local", "default": false, "options": 1, "outcome": "switched", "agentChanged": true,
        "loginChanged": true, "onFallback": "left", "follow": false, "threadSettings": false});
    assert_eq!(switched, shape);
    assert!(!switched.to_string().contains("secret"));
    let (_, default) = observe(&Caller::Local, "setThreadModel", &json!({"model": {"id": null}})).expect("tracked");
    assert_eq!((&default["default"], &default["options"]), (&json!(true), &json!(0)));

    let refused = crate::chat::work::ThreadRefused::error("read_only", "\"Asked\" is another bot's request");
    let (_, p) = failed(event, p, &refused).expect("reported");
    assert_eq!((&p["outcome"], &p["error"]), (&json!("failed"), &json!("read_only")));
}

#[test]
fn a_thread_rename_reports_the_names_length_never_the_name() {
    let b = json!({"botId": "b1", "taskId": "t1", "title": " Secret plan "});
    let (event, p) = observe(&Caller::Local, "renameWork", &b).expect("tracked");
    assert_eq!(event, Event::ThreadRenamed);
    let renamed = Value::Object(answered(event, p.clone(), &json!({})).expect("reported"));
    assert_eq!(renamed, json!({"client": "local", "length": 11, "by": "user", "outcome": "renamed"}));
    let refused = crate::chat::work::ThreadRefused::error("empty", "a thread's name can't be empty");
    let (_, p) = failed(event, p, &refused).expect("reported");
    assert_eq!((&p["outcome"], &p["error"]), (&json!("failed"), &json!("empty")));
}

#[test]
fn a_stop_says_whether_the_user_pressed_stop_or_esc_twice() {
    let pressed = props("stop", &json!({"botId": "b1"})).expect("tracked");
    assert_eq!(pressed, (Event::TurnStopped, json!({"via": "button", "client": "local"})));
    let keys = props("stop", &json!({"botId": "b1", "via": "doubleEsc"})).expect("tracked");
    assert_eq!(keys.1["via"], "double_esc");
    let other = props("stop", &json!({"botId": "b1", "via": "<script>"})).expect("tracked");
    assert_eq!(other.1["via"], "button", "only a fixed name");
    let thread = props("stopWork", &json!({"botId": "b1", "taskId": "t", "via": "doubleEsc"})).expect("tracked");
    assert_eq!(thread.1["via"], "double_esc");
}

#[test]
fn a_new_session_names_where_it_was_started_with_a_fixed_word() {
    let via = |b: Value| {
        let (event, p) = props("newSession", &b).expect("tracked");
        assert_eq!(event, Event::SessionReset);
        p["via"].clone()
    };
    assert_eq!(via(json!({"botId": "b1", "via": "command"})), "command");
    assert_eq!(via(json!({"botId": "b1", "via": "menu"})), "menu");
    assert_eq!(via(json!({"botId": "b1"})), "menu", "a client from before `/new`");
    assert_eq!(via(json!({"botId": "b1", "via": "something else"})), "menu", "never the value as sent");
}

#[test]
fn a_threads_options_report_what_changed_and_where_it_went() {
    let b = json!({"botId": "b1", "taskId": "t1", "mode": "bypassPermissions", "compaction": 300_000});
    let (event, p) = observe(&Caller::Local, "setThreadOptions", &b).expect("tracked");
    assert_eq!(event, Event::ThreadOptionsSet);
    let set = Value::Object(answered(event, p.clone(), &json!({"applied": "threadSettings"})).expect("reported"));
    let shape = json!({"client": "local", "follow": false, "mode": "bypassPermissions", "compaction": "tokens",
        "outcome": "set", "applied": "threadSettings"});
    assert_eq!(set, shape);
    let refused = crate::analytics::Refused::error("read_only", "a plan thread is read only");
    assert_eq!(failed(event, p, &refused).map(|(_, p)| p["error"].clone()), Some(json!("read_only")));
}
