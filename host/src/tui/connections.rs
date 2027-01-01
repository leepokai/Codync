//! Connection requests remain actionable in a terminal. Secrets stay in masked setup fields.
use super::app::{After, App, Editor, Entry, Overlay};
use super::l10n::{fill, tr};
use super::manage::{Fields, Input, Reconnect, Submit, choice_label, missing_runtime, reconnect};
use serde_json::{Value, json};

const LINK_COPIED: &str = "Sign-in link copied. Finish in the browser, then Enter checks. Ctrl+X cancels.";

#[derive(Clone, Copy)]
pub enum Step {
    Credentials,
    Catalog,
    Install,
    Installed,
    Authorize,
    SignIn,
    AppStart,
    AppCheck,
    Finish,
}

pub struct Connection {
    pub entry: String,
    pub request: Value,
    pub step: Step,
    pub metadata: Value,
}

fn input(name: &str, label: &str, secret: bool, required: bool) -> Input {
    Input {
        name: name.into(),
        label: label.into(),
        secret,
        required,
        multiline: false,
        placeholder: String::new(),
        ed: Editor::default(),
    }
}

/// What the setup form says until a step has more to say.
const NOTE: &str = "Saved securely; never added to chat. Esc closes.";

pub fn fields(entry: &Entry) -> Fields {
    let request = &entry.data["connectionRequest"];
    let (step, inputs) = match request["kind"].as_str() {
        Some("login") => (
            Step::Credentials,
            vec![
                input("username", "Username or email", false, true),
                input("value", "Password or op:// reference", true, true),
            ],
        ),
        Some("secret") => (
            Step::Credentials,
            vec![input("value", request["field"].as_str().unwrap_or("Credential or op:// reference"), true, true)],
        ),
        Some("app") => (Step::AppStart, vec![]),
        _ if request["connectorId"].is_string() => (Step::Installed, vec![]),
        _ => (Step::Catalog, vec![]),
    };
    Fields {
        title: request["title"].as_str().unwrap_or("Connection").into(),
        note: NOTE.into(),
        choices: vec![],
        choice: 0,
        inputs,
        cursor: 0,
        error: None,
        saving: false,
        submit: Submit::Connection(Box::new(Connection {
            entry: entry.id.clone(),
            request: request.clone(),
            step,
            metadata: Value::Null,
        })),
    }
}

/// The inputs of the chosen way to install, and the note above them; for one that can't run on `host`, no inputs and
/// why.
pub fn option_fields(f: &mut Fields, host: &str) {
    let Submit::Connection(c) = &f.submit else { return };
    if !matches!(c.step, Step::Install) {
        return;
    }
    if let Some(why) = missing_runtime(f, host) {
        f.note = why;
        f.inputs.clear();
        return;
    }
    f.note = NOTE.into();
    f.inputs = c.metadata["options"][f.choice]["inputs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| {
            let name = v["name"].as_str().unwrap_or("");
            let mut i = input(name, name, v["secret"] == true, v["required"] == true);
            i.ed = Editor::with(v["default"].as_str().unwrap_or(""));
            i.placeholder = v["description"].as_str().unwrap_or("").into();
            i
        })
        .collect();
    f.cursor = 0;
}

impl App {
    pub(super) fn open_connection(&mut self) {
        let Some(bot) = &self.selected else { return };
        let entry = self
            .lane(bot)
            .into_iter()
            .find(|e| {
                e.data["connectionRequest"]["status"] == "pending" && self.pick.as_ref().is_none_or(|id| *id == e.id)
            })
            .cloned();
        self.open_connection_of(entry.as_ref());
    }

    /// `C` on a pending connection request `entry`: its agent's sign-in, or its setup form.
    pub(in crate::tui) fn open_connection_of(&mut self, entry: Option<&Entry>) {
        if let Some(entry) = entry {
            let request = &entry.data["connectionRequest"];
            if request["kind"] == "agent" {
                let backend = request["backend"].as_str().unwrap_or_default();
                // The host completes the request and resends the messages once a check finds it signed in.
                match request["loginProfile"].as_str() {
                    // The login that refused is the bot's login profile: its sign-in (an API key's key form) opens over
                    // the agent's sheet.
                    Some(login_profile) => {
                        self.open_agent(backend, false);
                        self.sign_in_login_profile(backend, login_profile);
                    }
                    None => self.open_agent(backend, true),
                }
            } else {
                self.overlays.push(Overlay::Fields(Box::new(fields(entry))));
            }
        } else {
            self.flash("No pending connection request here");
        }
    }

    pub(super) fn submit_connection(&self, f: &Fields, values: &serde_json::Map<String, Value>) {
        let Submit::Connection(c) = &f.submit else { return };
        let (method, args, reply) = match c.step {
            Step::Credentials => (
                "connectorRequestFinish",
                json!({"entryId":c.entry,"value":values.get("value"),"username":values.get("username")}),
                Step::Finish,
            ),
            Step::Catalog => ("connectorInfo", json!({"registryName":c.request["registryName"]}), Step::Catalog),
            Step::Install => (
                "installConnector",
                json!({"registryName":c.metadata["name"],"option":c.metadata["options"][f.choice]["id"],"inputs":values}),
                Step::Install,
            ),
            Step::Installed => ("connectors", json!({}), Step::Installed),
            Step::Authorize if f.choice == 0 => {
                ("connectorSignIn", json!({"id":c.request["connectorId"],"showsCode":true}), Step::SignIn)
            }
            Step::AppStart => ("composioConnect", json!({"toolkit":c.request["toolkit"]}), Step::AppStart),
            Step::AppCheck if c.metadata["status"] == "needsFields" => (
                "composioConnectFields",
                json!({"toolkit":c.request["toolkit"],"mode":c.metadata["mode"],"fields":values}),
                Step::AppCheck,
            ),
            Step::AppCheck => ("composioConnection", json!({"id":c.metadata["connection"]}), Step::AppCheck),
            _ => (
                "connectorRequestFinish",
                json!({"entryId":c.entry,"connectorId":c.request["connectorId"]}),
                Step::Finish,
            ),
        };
        self.call(method, args, After::Connection(c.entry.clone(), reply));
    }

    pub(super) fn connection_reply(&mut self, id: &str, step: Step, result: Result<Value, String>) {
        let Some(index) = self.overlays.iter().position(
            |o| matches!(o, Overlay::Fields(f) if matches!(&f.submit, Submit::Connection(c) if c.entry == id)),
        ) else {
            return;
        };
        let Overlay::Fields(f) = &mut self.overlays[index] else { return };
        f.saving = false;
        let value = match result {
            Ok(v) => v,
            Err(e) => {
                f.error = Some(e);
                return;
            }
        };
        f.error = None;
        let Submit::Connection(c) = &mut f.submit else { return };
        let mut finish = false;
        match step {
            Step::Finish => {
                self.overlays.remove(index);
                self.flash("Connection request updated");
                return;
            }
            Step::Catalog => {
                f.choices = value["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|o| choice_label(o["id"].as_str().unwrap_or("Setup").to_owned(), o))
                    .collect();
                if f.choices.is_empty() {
                    f.error = Some("Codync can't set this connector up here.".into());
                    return;
                }
                c.metadata = value;
                c.step = Step::Install;
                f.choice = 0;
                option_fields(f, &self.host);
            }
            Step::Install | Step::Installed => {
                let connector = if matches!(step, Step::Install) {
                    value["connector"].clone()
                } else {
                    value["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|v| v["id"] == c.request["connectorId"])
                        .cloned()
                        .unwrap_or(Value::Null)
                };
                if connector.is_null() {
                    f.error = Some("This connector is no longer installed.".into());
                    return;
                }
                c.request["connectorId"] = connector["id"].clone();
                for i in &mut f.inputs {
                    i.ed.clear();
                }
                f.inputs.clear();
                f.cursor = 0;
                // It never signed in, or its server refused the sign-in it holds: checking that again can't mend it.
                if connector["auth"] == "signedOut" || reconnect(&connector) == Some(Reconnect::SignIn) {
                    c.step = Step::Authorize;
                    f.choices = vec!["Sign in".into(), "Check again".into()];
                    f.choice = 0;
                } else {
                    c.step = Step::Finish;
                    finish = true;
                }
            }
            Step::SignIn => {
                c.step = Step::Authorize;
                f.choice = 1;
                let url = value["url"].as_str().unwrap_or_default();
                let opened = super::manage::open_browser(url, &self.url);
                // A sign-in with a code (GitHub): the code is what to paste on the page.
                if let Some(code) = value["code"].as_str() {
                    super::app::copy(code);
                    let next = tr(if opened {
                        "Code {code} copied. Paste it on the sign-in page, then Enter checks. Ctrl+X cancels."
                    } else {
                        "Code {code} copied: paste it at {url}, then Enter checks. Ctrl+X cancels."
                    });
                    f.note = fill(&next, &[("code", code), ("url", url)]);
                } else {
                    super::app::copy(url);
                    f.note = LINK_COPIED.into();
                }
            }
            Step::AppStart | Step::AppCheck => {
                if value["status"] == "active" {
                    c.request["connectorId"] =
                        format!("composio-{}", c.request["toolkit"].as_str().unwrap_or("")).into();
                    c.step = Step::Finish;
                    f.inputs.clear();
                    finish = true;
                } else {
                    if matches!(step, Step::AppStart) || value["status"] == "needsFields" {
                        c.metadata = value.clone();
                        f.inputs = value["fields"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|v| {
                                input(
                                    v["name"].as_str().unwrap_or(""),
                                    v["label"].as_str().unwrap_or("Credential"),
                                    v["secret"] != false,
                                    v["required"] != false,
                                )
                            })
                            .collect();
                    }
                    c.step = Step::AppCheck;
                    if let Some(url) = value["url"].as_str() {
                        f.note = LINK_COPIED.into();
                        super::app::copy(url);
                        super::manage::open_browser(url, &self.url);
                    }
                    if matches!(step, Step::AppCheck) {
                        f.error = Some("Not connected yet. Finish signing in, then check again.".into());
                    }
                }
            }
            Step::Credentials | Step::Authorize => {}
        }
        if finish {
            f.saving = true;
            let Submit::Connection(c) = &f.submit else { return };
            let args = json!({"entryId":c.entry,"connectorId":c.request["connectorId"]});
            self.call("connectorRequestFinish", args, After::Connection(id.into(), Step::Finish));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::app::Kind;
    use super::*;
    use crate::LockExt;
    async fn fixture() -> (
        App,
        tokio::sync::mpsc::UnboundedReceiver<super::super::app::Msg>,
        std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use axum::{Json, Router, extract::Path, routing::post};
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let received = calls.clone();
        let router = Router::new().route("/api/{method}", post(move |Path(method): Path<String>, Json(body): Json<Value>| {
            let received = received.clone();
            async move {
                received.locked().push(json!({"method":method,"body":body}));
                Json(match method.as_str() {
                    "connectorInfo" => json!({"name":"fixture","options":[{"id":"local","inputs":[{"name":"key","secret":true,"required":true}]}]}),
                    "installConnector" => json!({"connector":{"id":"connector","auth":"signedOut"}}),
                    "connectorSignIn" => {
                        json!({"url":"https://github.com/login/device","callback":"host","code":"ABCD-1234"})
                    }
                    "composioConnect" => json!({"status":"needsFields","mode":"apiKey","fields":[{"name":"token","label":"Token","secret":true}]}),
                    "composioConnectFields" => json!({"status":"active"}),
                    "loginShellVariables" => json!({"names":["HOME","OPENAI_API_KEY"]}),
                    _ => json!({}),
                })
            }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        // A computer elsewhere (the TUI over SSH), so no browser opens.
        (App::new(super::super::net::Client::new(&url, Some("fixture")), tx, String::new()), rx, calls, task)
    }

    fn open(app: &mut App, request: &Value) {
        let e = Entry {
            id: "request".into(),
            seq: 1,
            turn: 1,
            kind: Kind::Notice,
            data: json!({"connectionRequest":request}),
            created_at: 0,
        };
        app.overlays.push(Overlay::Fields(Box::new(fields(&e))));
    }

    fn key(app: &mut App, code: crossterm::event::KeyCode, modifiers: crossterm::event::KeyModifiers) {
        app.on_key(crossterm::event::KeyEvent::new(code, modifiers));
    }

    async fn reply(app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<super::super::app::Msg>) {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(3), rx.recv()).await.unwrap().unwrap();
        app.on_msg(msg);
    }

    #[tokio::test]
    async fn credentials_submit_the_exact_secret_and_esc_sends_nothing() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, mut rx, calls, server) = fixture().await;
        open(&mut app, &json!({"kind":"login","status":"pending"}));
        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("fields") };
        f.inputs[0].ed = Editor::with("name");
        f.inputs[1].ed = Editor::with(" secret with spaces ");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        assert!(app.overlays.is_empty());
        assert_eq!(
            calls.locked()[0]["body"],
            json!({"entryId":"request","username":"name","value":" secret with spaces "})
        );
        open(&mut app, &json!({"kind":"secret","status":"pending"}));
        key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(calls.locked().len(), 1);
        server.abort();
    }

    #[tokio::test]
    async fn registry_request_installs_signs_in_and_finishes() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, mut rx, calls, server) = fixture().await;
        open(&mut app, &json!({"kind":"connector","status":"pending","registryName":"fixture"}));
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("fields") };
        assert!(f.inputs[0].secret);
        f.inputs[0].ed = Editor::with("fixture-key");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        // A sign-in with a code, and no browser here: the note names the code and the page.
        let Some(Overlay::Fields(f)) = app.overlays.last() else { panic!("fields") };
        assert!(f.note.contains("ABCD-1234") && f.note.contains("https://github.com/login/device"), "{}", f.note);
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        let calls = calls.locked();
        let methods: Vec<_> = calls.iter().map(|c| c["method"].as_str().unwrap()).collect();
        assert_eq!(methods, ["connectorInfo", "installConnector", "connectorSignIn", "connectorRequestFinish"]);
        assert_eq!(calls[1]["body"]["inputs"]["key"], "fixture-key");
        assert_eq!(calls[2]["body"]["showsCode"], true);
        assert_eq!(calls[3]["body"]["connectorId"], "connector");
        assert!(app.overlays.is_empty());
        server.abort();
    }

    #[tokio::test]
    async fn a_sign_in_the_server_refused_is_offered_again_not_only_checked() {
        let (mut app, _rx, calls, server) = fixture().await;
        open(&mut app, &json!({"kind":"connection","status":"pending","connectorId":"connector"}));
        let refused = json!({"items":[{"id":"connector","auth":"signedIn","needsReconnect":true}]});
        app.connection_reply("request", Step::Installed, Ok(refused));
        let Some(Overlay::Fields(f)) = app.overlays.last() else { panic!("fields") };
        assert_eq!((f.choices.join(", "), f.choice), ("Sign in, Check again".to_owned(), 0));
        assert!(calls.locked().is_empty(), "it isn't checked first");
        server.abort();
    }

    #[tokio::test]
    async fn a_requested_connector_whose_runtime_isnt_here_says_why_and_wont_install() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, _rx, calls, server) = fixture().await;
        app.host = "Mac".into();
        open(&mut app, &json!({"kind":"connector","status":"pending","registryName":"fixture"}));
        let token = json!([{"name":"key","secret":true,"required":true}]);
        let info = json!({"name":"fixture","options":[{"id":"remote:0","inputs":[]},{"id":"package:0","inputs":token,"missing":"docker"}]});
        app.connection_reply("request", Step::Catalog, Ok(info));
        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("fields") };
        assert_eq!(f.choices[1], "package:0 · Needs docker");
        f.choice = 1;
        option_fields(f, "Mac");
        assert!(f.inputs.is_empty());
        assert_eq!(f.note, "Runs with docker, which isn't installed on Mac.");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let Some(Overlay::Fields(f)) = app.overlays.last() else { panic!("fields") };
        assert!(!f.saving && f.error.is_some(), "refused here");
        assert!(calls.locked().is_empty(), "nothing sent");
        server.abort();
    }

    #[tokio::test]
    async fn hosted_app_fields_finish_only_after_active_status() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, mut rx, calls, server) = fixture().await;
        open(&mut app, &json!({"kind":"app","status":"pending","toolkit":"fixture"}));
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("fields") };
        assert!(f.inputs[0].secret);
        f.inputs[0].ed = Editor::with("fixture-token");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        reply(&mut app, &mut rx).await;
        assert!(app.overlays.is_empty());
        assert_eq!(calls.locked()[2]["body"]["connectorId"], "composio-fixture");
        server.abort();
    }

    #[tokio::test]
    async fn agent_sign_in_request_opens_the_agent_sheet_checking_again() {
        let (mut app, mut rx, calls, server) = fixture().await;
        let request = json!({"kind":"agent","status":"pending","title":"Claude Code","backend":"claude"});
        let e = Entry {
            id: "card".into(),
            seq: 1,
            turn: 1,
            kind: Kind::Notice,
            data: json!({"connectionRequest":request}),
            created_at: 0,
        };
        app.entries.entry("bot".into()).or_default().insert(1, e);
        app.selected = Some("bot".into());
        // Looking signed in doesn't skip the check: this agent just refused a turn.
        app.backends = vec![json!({"id":"claude","signedIn":true})];
        app.open_connection();
        let Some(Overlay::Agent(a)) = app.overlays.last() else { panic!("agent sheet") };
        assert_eq!((a.backend.as_str(), a.busy), ("claude", true));
        reply(&mut app, &mut rx).await;
        assert_eq!(calls.locked()[0], json!({"method":"agentAuth","body":{"backend":"claude"}}));

        // A request of a bot on a login profile this app hasn't heard of opens no sign-in: its kind isn't known, and
        // an API key's variables never go to a terminal.
        app.overlays.clear();
        let entry = app.entries.get_mut("bot").and_then(|lane| lane.get_mut(&1)).expect("the card");
        entry.data["connectionRequest"]["loginProfile"] = "a1".into();
        app.open_connection();
        assert!(matches!(app.overlays.last(), Some(Overlay::Agent(a)) if !a.busy), "no check of the own login");
        reply(&mut app, &mut rx).await;
        let sign_in = || calls.locked().iter().find(|call| call["method"] == "agentSetup").cloned();
        assert_eq!(calls.locked()[1]["method"], "refreshBackends");
        assert_eq!(sign_in(), None);

        // Once it knows the account login profile, the request signs that one in, not the computer's own login.
        app.overlays.clear();
        let profiles = json!([{"id":"a1","kind":"account","signedIn":false}]);
        app.backends =
            vec![json!({"id":"claude","signedIn":true,"loginProfileSignIn":"terminal","loginProfiles":profiles})];
        app.open_connection();
        let asked = async || {
            let call = async {
                loop {
                    if let Some(call) = sign_in() {
                        return call;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            };
            tokio::time::timeout(std::time::Duration::from_secs(3), call)
                .await
                .expect("the sign-in terminal is asked for")
        };
        assert_eq!(asked().await["body"]["loginProfile"], "a1");

        // Only a terminal on the computer's own screen asks for its browser; another gets the code any device can use.
        for browser in [false, true] {
            app.browser_sign_in = browser;
            for login_profile in [None, Some("a1")] {
                calls.locked().clear();
                match login_profile {
                    Some(id) => app.sign_in_login_profile("claude", id),
                    None => app.start_setup("claude", "login", None, &json!({"cols": 80, "rows": 24})),
                }
                let call = asked().await;
                assert_eq!(call["body"]["loginMode"] == "browser", browser, "{call}");
            }
        }
        server.abort();
    }

    #[tokio::test]
    async fn an_api_key_sign_in_request_opens_its_key_form_which_saves_removes_and_imports() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, mut rx, calls, server) = fixture().await;
        let profiles = json!([{"id":"k1","kind":"apiKey","name":null,"signedIn":true,"vars":["OPENAI_API_KEY"]}]);
        app.backends = vec![json!({"id":"codex","installed":true,"signedIn":true,"loginProfiles":profiles})];
        let request = json!({"kind":"agent","status":"pending","backend":"codex","loginProfile":"k1"});
        let card = Entry {
            id: "card".into(),
            seq: 1,
            turn: 1,
            kind: Kind::Notice,
            data: json!({"connectionRequest":request}),
            created_at: 0,
        };
        app.entries.entry("bot".into()).or_default().insert(1, card);
        app.selected = Some("bot".into());
        app.open_connection();
        let sent = || calls.locked().last().cloned().expect("a call");
        let keys = |vars: Value, import: Value| json!({"method":"setLoginProfileKeys","body":{"loginProfile":"k1","vars":vars,"import":import}});

        // No terminal: the key form, over the agent's sheet. A saved value never shows.
        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("the key form") };
        let names: Vec<_> = f.inputs.iter().map(|i| (i.name.as_str(), i.ed.text.as_str(), i.secret)).collect();
        assert_eq!(names, [("OPENAI_API_KEY", "", true), ("+name", "", false), ("+value", "", true)]);
        assert_eq!(f.inputs[0].placeholder, "Saved (type to replace)");
        f.inputs[1].ed = Editor::with("OPENAI_BASE_URL");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("the key form stays") };
        assert_eq!(f.error.as_deref(), Some("Value is required."), "a named variable needs its value");
        f.inputs[2].ed = Editor::with("https://example.com");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        assert_eq!(sent(), keys(json!({"OPENAI_BASE_URL":"https://example.com"}), json!([])));
        assert!(matches!(app.overlays.last(), Some(Overlay::Agent(_))), "saved: back on the agent's sheet");

        // ^x on a saved variable removes it: an empty value.
        app.open_login_keys("codex", "k1");
        key(&mut app, KeyCode::Char('x'), KeyModifiers::CONTROL);
        reply(&mut app, &mut rx).await;
        assert_eq!(sent(), keys(json!({"OPENAI_API_KEY":""}), json!([])));

        // ^l lists the login shell's variables; space ticks, ↵ imports the ticked ones and saves what was typed.
        app.open_login_keys("codex", "k1");
        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("the key form") };
        f.inputs[0].ed = Editor::with("typed-before-import");
        key(&mut app, KeyCode::Char('l'), KeyModifiers::CONTROL);
        reply(&mut app, &mut rx).await;
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        let Some(Overlay::KeyImport(i)) = app.overlays.last() else { panic!("the import list") };
        assert_eq!((i.names.as_deref().map(<[String]>::len), i.importing), (Some(2), false), "nothing ticked yet");
        key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        key(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        reply(&mut app, &mut rx).await;
        assert_eq!(sent(), keys(json!({"OPENAI_API_KEY":"typed-before-import"}), json!(["OPENAI_API_KEY"])));
        assert!(matches!(app.overlays.last(), Some(Overlay::Agent(_))), "the list and the form both close");
        server.abort();
    }

    #[test]
    fn login_fields_mask_the_password_and_keep_it_out_of_chat() {
        let e = Entry {
            id: "r".into(),
            seq: 1,
            turn: 1,
            kind: Kind::Notice,
            data: json!({"connectionRequest":{"kind":"login","status":"pending"}}),
            created_at: 0,
        };
        let f = fields(&e);
        assert!(!f.inputs[0].secret);
        assert!(f.inputs[1].secret);
        assert!(f.inputs.iter().all(|i| i.ed.text.is_empty()));
        assert!(matches!(f.submit, Submit::Connection(c) if matches!(c.step, Step::Credentials)));
    }
}
