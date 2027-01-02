//! An installed connector's page: whether bots can use it, how it was set up, the tools it lists, and Reconnect
//! when its sign-in ended or its saved key was refused (`connectorDetails`).

use std::borrow::Cow;
use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::super::app::{App, Editor, Overlay};
use super::super::l10n::{fill, tr};
use super::{Fields, Input, Reply, Submit, ctrl, s};

pub struct ConnectorPage {
    pub id: String,
    /// The listing's item until `connectorDetails` answers, then its answer.
    pub page: Value,
    /// `connectorDetails` is on its way (it starts the connector, which can take a while).
    pub loading: bool,
    /// The number of the latest `connectorDetails` asked for; an answer to an older one is dropped.
    pub check: u64,
    /// Lines down from the top.
    pub scroll: usize,
    /// Set by the last draw, for clamping the scroll.
    pub max_scroll: Cell<usize>,
}

/// The first host with an installed connector's page (`connectorDetails`) and `needsReconnect` in its listing: an
/// older one answers `unknown method`, so its connectors keep the sign-in they had.
pub(in crate::tui) const CONNECTOR_PAGE_SINCE: &str = "2.62.0";

impl App {
    /// Whether the computer's host has installed connector pages.
    pub(in crate::tui) fn has_connector_page(&self) -> bool {
        crate::compat::at_least(&self.host_version, CONNECTOR_PAGE_SINCE)
    }
}

/// On a host without the page: whether connector `c` still offers its sign-in (signed out, or one that can replace
/// its token with a sign-in).
pub fn signs_in(c: &Value) -> bool {
    c["auth"] == "signedOut" || c["canSignIn"] == true
}

/// What Reconnect does for a connector, by how it signs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reconnect {
    /// OAuth: its sign-in again.
    SignIn,
    /// Saved keys: new values for these names.
    Keys(Vec<String>),
    /// Nothing to sign in to: check it again.
    CheckAgain,
}

/// What the page's Connection section says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    Checking,
    /// Its sign-in ended or its key was refused: why.
    NeedsReconnect(String),
    /// It failed to start or answer: the error.
    Problem(String),
    Connected,
}

impl Connection {
    /// The section's title and the line under it.
    pub fn lines(&self) -> (Cow<'static, str>, String) {
        match self {
            Self::Checking => (tr("Checking…"), String::new()),
            Self::NeedsReconnect(why) => (tr("Needs reconnecting"), tr(why).into_owned()),
            Self::Problem(error) => (tr("Connection problem"), tr(error).into_owned()),
            Self::Connected => {
                (tr("Connected"), tr("A bot can use it once you turn it on in the bot's settings.").into_owned())
            }
        }
    }
}

/// Text at `k`, `None` when missing or empty.
fn text<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v[k].as_str().filter(|t| !t.is_empty())
}

/// The connector's latest error: its last check's (`details`' `error`), else the one its health recorded.
pub fn last_error(c: &Value) -> Option<&str> {
    text(c, "error").or_else(|| text(&c["health"], "error"))
}

/// Reconnect for a connector (a `connectors` item or a `connectorDetails` answer), when it needs one.
pub fn reconnect(c: &Value) -> Option<Reconnect> {
    if c["needsReconnect"] != true {
        return None;
    }
    let oauth = c["signIn"] == "oauth" || c["auth"].as_str().is_some_and(|a| a != "none");
    let keys: Vec<String> =
        c["keys"].as_array().into_iter().flatten().filter_map(Value::as_str).map(Into::into).collect();
    Some(if oauth {
        Reconnect::SignIn
    } else if keys.is_empty() || c["signIn"] == "none" {
        Reconnect::CheckAgain
    } else {
        Reconnect::Keys(keys)
    })
}

/// Whether Connect signs connector `c` in rather than checking it: it never signed in, or its server refused the
/// sign-in it holds, which checking it again can't mend.
pub fn connect_signs_in(c: &Value) -> bool {
    c["auth"] == "signedOut" || reconnect(c) == Some(Reconnect::SignIn)
}

/// The Connection section for the page's connector, `loading` while its details are on their way.
pub fn connection(c: &Value, loading: bool) -> Connection {
    if c["needsReconnect"] == true {
        let why = text(&c["health"], "error")
            .map_or_else(|| tr("The sign-in ended. Reconnect so bots can use it.").into_owned(), str::to_owned);
        return Connection::NeedsReconnect(why);
    }
    if loading {
        return Connection::Checking;
    }
    match last_error(c) {
        Some(error) if c["health"]["state"] == "failed" || text(c, "error").is_some() => {
            Connection::Problem(error.to_owned())
        }
        _ => Connection::Connected,
    }
}

/// The Setup section's rows: where it came from, where it runs, how it signs in.
pub fn setup_rows(c: &Value) -> Vec<(Cow<'static, str>, String)> {
    let source = text(c, "source").unwrap_or(if c["kind"] == "composio" {
        "composio"
    } else if text(c, "registryName").is_some() {
        "registry"
    } else if text(c, "command").is_some() {
        "local"
    } else {
        "remote"
    });
    let from = match source {
        "registry" => format!("{} · {}", tr("MCP Registry"), s(c, "registryName")),
        "local" => tr("Command on this computer").into_owned(),
        "composio" => tr("Through Composio").into_owned(),
        _ => tr("Custom URL").into_owned(),
    };
    let mut rows = vec![(tr("Installed from"), from)];
    if let Some(url) = text(c, "url") {
        rows.push((tr("Address"), url.to_owned()));
    } else if let Some(command) = text(c, "command") {
        rows.push((tr("Command"), command.to_owned()));
    }
    let keys: Vec<&str> = c["keys"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let auth = s(c, "auth");
    let sign_in = if c["signIn"] == "oauth" || (!auth.is_empty() && auth != "none") {
        let state = if auth == "signedIn" { tr("Signed in") } else { tr("Signed out") };
        format!("{} · {state}", tr("OAuth sign-in"))
    } else if keys.is_empty() {
        tr("No sign-in").into_owned()
    } else {
        format!("{}: {}", tr("Saved keys"), keys.join(", "))
    };
    rows.push((tr("Sign-in"), sign_in));
    rows
}

/// The Tools section's title: with the count once the check listed them.
pub fn tools_title(c: &Value) -> String {
    match c["toolCount"].as_u64() {
        Some(n) => fill(&tr("Tools ({count})"), &[("count", &n.to_string())]),
        None => tr("Tools").into_owned(),
    }
}

impl App {
    /// Opens installed connector `c`'s page (a `connectors` item) and checks it.
    pub(in crate::tui) fn open_connector(&mut self, c: &Value) {
        let id = s(c, "id");
        self.overlays.push(Overlay::Connector(ConnectorPage {
            id: id.clone(),
            page: c.clone(),
            loading: true,
            check: 0,
            scroll: 0,
            max_scroll: Cell::default(),
        }));
        self.load_connector(&id);
    }

    /// Asks for connector `id`'s details again; its page says Checking… meanwhile.
    fn load_connector(&mut self, id: &str) {
        // Every open page of this connector gets the same new number, so the one answer settles them all.
        let check = self
            .overlays
            .iter()
            .filter_map(|o| match o {
                Overlay::Connector(p) if p.id == id => Some(p.check),
                _ => None,
            })
            .max()
            .map_or(0, |n| n + 1);
        for o in &mut self.overlays {
            if let Overlay::Connector(p) = o
                && p.id == id
            {
                p.loading = true;
                p.check = check;
            }
        }
        self.sheet("connectorDetails", json!({"id": id}), Reply::ConnectorDetails(id.to_owned(), check));
    }

    /// `connectorDetails`' answer (or why it failed) to check number `check` for the page of connector `id`; an
    /// answer to an older check than the page's latest is dropped, so it can't bring back an old error.
    pub(in crate::tui) fn connector_loaded(&mut self, id: &str, check: u64, res: Result<&Value, &str>) {
        for o in &mut self.overlays {
            if let Overlay::Connector(p) = o
                && p.id == id
                && p.check == check
            {
                p.loading = false;
                match res {
                    Ok(v) => p.page = v.clone(),
                    Err(e) => p.page["error"] = e.into(),
                }
            }
        }
    }

    /// Reconnect `c` (a listing item or a page): its sign-in, a form for its keys, or a check again.
    pub(in crate::tui) fn reconnect_connector(&mut self, c: &Value, way: Reconnect) {
        let id = s(c, "id");
        match way {
            Reconnect::SignIn => self.connector_sign_in(&id),
            Reconnect::Keys(names) => {
                let note = tr("Keys are saved on {name} only.").replace("{name}", &self.host);
                self.overlays.push(Overlay::Fields(Box::new(key_fields(s(c, "name"), note, id, &names))));
            }
            Reconnect::CheckAgain => {
                if self.overlays.iter().any(|o| matches!(o, Overlay::Connector(p) if p.id == id)) {
                    self.load_connector(&id);
                } else {
                    self.open_connector(c);
                }
            }
        }
    }

    pub(in crate::tui) fn connector_sign_in(&mut self, id: &str) {
        self.flash("Starting the sign-in…");
        self.sheet("connectorSignIn", json!({"id": id, "showsCode": true}), Reply::SignIn);
    }

    /// New keys went through: the page checks the connector again.
    pub(in crate::tui) fn connector_keys_saved(&mut self, id: &str) {
        self.load_connector(id);
    }

    pub(in crate::tui) fn connector_key(&mut self, mut p: ConnectorPage, k: KeyEvent) -> Option<Overlay> {
        let max = p.max_scroll.get();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Char('r') if ctrl(k) => {
                self.call("connectors", json!({}), super::super::app::After::Connectors);
                let id = p.id.clone();
                self.overlays.push(Overlay::Connector(p));
                self.load_connector(&id);
                return None;
            }
            KeyCode::Char('r') => {
                // A second Check again while one runs would start the connector twice.
                if let Some(way) = reconnect(&p.page).filter(|w| !(p.loading && *w == Reconnect::CheckAgain)) {
                    let page = p.page.clone();
                    self.overlays.push(Overlay::Connector(p));
                    self.reconnect_connector(&page, way);
                    return None;
                }
            }
            KeyCode::Char('s') if p.page["canSignIn"] == true => self.connector_sign_in(&p.id),
            KeyCode::Char('x') => {
                let confirm = super::market::remove_confirm(p.id.clone(), &s(&p.page, "name"), false);
                self.overlays.push(Overlay::Connector(p));
                self.overlays.push(Overlay::Confirm(confirm));
                return None;
            }
            KeyCode::Down | KeyCode::Char('j') => p.scroll = (p.scroll + 1).min(max),
            KeyCode::Up | KeyCode::Char('k') => p.scroll = p.scroll.saturating_sub(1),
            _ => {}
        }
        Some(Overlay::Connector(p))
    }
}

/// The form for new values of connector `id`'s saved keys `names`.
fn key_fields(title: String, note: String, id: String, names: &[String]) -> Fields {
    let inputs = names
        .iter()
        .map(|name| Input {
            name: name.clone(),
            label: name.clone(),
            secret: true,
            required: false,
            multiline: false,
            placeholder: String::new(),
            ed: Editor::default(),
        })
        .collect();
    Fields {
        title,
        note,
        choices: vec![],
        choice: 0,
        inputs,
        cursor: 0,
        error: None,
        saving: false,
        submit: Submit::ConnectorKeys(id),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{Overlay, test_app};
    use super::super::Submit;
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};

    #[test]
    fn reconnect_follows_how_the_connector_signs_in() {
        assert_eq!(reconnect(&json!({"needsReconnect": false, "auth": "signedOut"})), None);
        assert_eq!(reconnect(&json!({"needsReconnect": true, "auth": "signedOut"})), Some(Reconnect::SignIn));
        assert_eq!(
            reconnect(&json!({"needsReconnect": true, "signIn": "key", "auth": "none", "keys": ["API_KEY"]})),
            Some(Reconnect::Keys(vec!["API_KEY".into()]))
        );
        // A listing item has no `signIn`: its saved keys say it.
        assert_eq!(
            reconnect(&json!({"needsReconnect": true, "auth": "none", "keys": ["Authorization"]})),
            Some(Reconnect::Keys(vec!["Authorization".into()]))
        );
        assert_eq!(
            reconnect(&json!({"needsReconnect": true, "signIn": "none", "auth": "none", "keys": []})),
            Some(Reconnect::CheckAgain)
        );
    }

    #[test]
    fn connection_says_what_bots_can_do_with_it() {
        let refused = json!({"needsReconnect": true, "health": {"state": "rejected", "error": "401 Unauthorized"}});
        assert_eq!(connection(&refused, true), Connection::NeedsReconnect("401 Unauthorized".into()));
        assert_eq!(
            connection(&json!({"needsReconnect": true, "health": null}), false),
            Connection::NeedsReconnect("The sign-in ended. Reconnect so bots can use it.".into())
        );
        assert_eq!(connection(&json!({"needsReconnect": false}), true), Connection::Checking);
        assert_eq!(
            connection(&json!({"needsReconnect": false, "error": "spawn failed"}), false),
            Connection::Problem("spawn failed".into())
        );
        let failed = json!({"needsReconnect": false, "health": {"state": "failed", "error": "timed out"}});
        assert_eq!(connection(&failed, false), Connection::Problem("timed out".into()));
        assert_eq!(
            connection(&json!({"needsReconnect": false, "health": {"state": "ok"}}), false),
            Connection::Connected
        );
    }

    #[test]
    fn setup_names_where_it_came_from_and_how_it_signs_in() {
        let registry = json!({"source": "registry", "registryName": "io.github/notion", "url": "https://mcp.notion.com",
            "signIn": "oauth", "auth": "signedIn", "keys": []});
        let rows = setup_rows(&registry);
        let values: Vec<&str> = rows.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["MCP Registry · io.github/notion", "https://mcp.notion.com", "OAuth sign-in · Signed in"]);
        let local = json!({"command": "npx", "auth": "none", "keys": ["A", "B"]});
        let rows = setup_rows(&local);
        assert_eq!(rows[0].1, "Command on this computer");
        assert_eq!((rows[1].0.as_ref(), rows[1].1.as_str()), ("Command", "npx"));
        assert_eq!(rows[2].1, "Saved keys: A, B");
        assert_eq!(setup_rows(&json!({"kind": "composio", "auth": "none"}))[1].1, "No sign-in");
        assert_eq!(tools_title(&json!({"toolCount": 3})), "Tools (3)");
        assert_eq!(tools_title(&json!({"toolCount": null})), "Tools");
    }

    #[tokio::test]
    async fn one_answer_settles_every_open_page_of_the_connector() {
        let mut app = test_app();
        let c = json!({"id": "c1", "name": "C"});
        app.open_connector(&c);
        app.open_connector(&c);
        app.load_connector("c1");
        let checks: Vec<u64> = app
            .overlays
            .iter()
            .filter_map(|o| if let Overlay::Connector(p) = o { Some(p.check) } else { None })
            .collect();
        assert_eq!(checks.len(), 2);
        assert_eq!(checks[0], checks[1]);
        app.connector_loaded("c1", checks[0], Ok(&json!({"id": "c1"})));
        assert!(app.overlays.iter().all(|o| !matches!(o, Overlay::Connector(p) if p.loading)));
    }

    #[tokio::test]
    async fn reconnect_on_a_refused_key_asks_for_new_values_then_checks_again() {
        let mut app = test_app();
        app.open_connector(&json!({"id": "c1", "name": "Linear", "needsReconnect": true, "auth": "none",
            "keys": ["Authorization"]}));
        app.connector_loaded(
            "c1",
            1,
            Ok(&json!({"id": "c1", "name": "Linear", "needsReconnect": true, "signIn": "key", "auth": "none",
                "keys": ["Authorization"], "health": {"state": "rejected", "error": "401"}, "tools": []})),
        );
        app.on_key(KeyEvent::from(KeyCode::Char('r')));
        let Some(Overlay::Fields(f)) = app.overlays.last() else { panic!("the key form is open") };
        assert!(matches!(&f.submit, Submit::ConnectorKeys(id) if id == "c1"));
        assert_eq!(f.inputs.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Authorization"]);
        assert!(f.inputs[0].secret && !f.inputs[0].required);

        app.on_sheet_reply(Reply::ConnectorKeysSaved("c1".into()), Ok(json!({})));
        let Some(Overlay::Connector(p)) = app.overlays.last() else { panic!("back on the page") };
        assert!(p.loading, "the page checks the connector again");
    }

    #[tokio::test]
    async fn check_again_is_ignored_while_the_page_checks() {
        let mut app = test_app();
        app.open_connector(&json!({"id": "c1", "name": "Plain", "needsReconnect": true, "auth": "none", "keys": []}));
        let check = |app: &App| match app.overlays.last() {
            Some(Overlay::Connector(p)) => (p.check, p.loading),
            _ => panic!("the page is open"),
        };
        let before = check(&app);
        assert!(before.1);
        app.on_key(KeyEvent::from(KeyCode::Char('r')));
        assert_eq!(check(&app), before, "no second check starts");
    }

    /// A form of several saved keys: nothing typed says so without asking the host; one typed key sends only it.
    #[tokio::test]
    async fn the_key_form_sends_only_what_was_typed_and_needs_at_least_one() {
        use super::super::super::app::{App, next_request, recording_host};
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        let names = ["Authorization".to_owned(), "Org".to_owned()];
        app.overlays.push(Overlay::Fields(Box::new(key_fields("Linear".into(), String::new(), "c1".into(), &names))));

        app.on_key(KeyEvent::from(KeyCode::Enter));
        let Some(Overlay::Fields(f)) = app.overlays.last() else { panic!("the form stays open") };
        assert_eq!(f.error.as_deref(), Some("Type at least one key."));
        assert!(!f.saving);
        let quiet = tokio::time::timeout(std::time::Duration::from_millis(300), requests.recv()).await;
        assert!(quiet.is_err(), "nothing typed asks nothing of the host");

        let Some(Overlay::Fields(f)) = app.overlays.last_mut() else { panic!("the form stays open") };
        f.inputs[1].ed = Editor::with("org-7");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let request = next_request(&mut requests).await;
        assert!(request.contains("credentialUpdateConnector"), "{request}");
        assert!(request.contains("org-7") && !request.contains("Authorization"), "{request}");
    }

    /// ↵ on an installed connector: its page on a host that has one, its sign-in on an older host (which has no
    /// `connectorDetails` and lists a signed-out connector without `needsReconnect`).
    #[tokio::test]
    async fn enter_opens_the_page_only_on_a_host_that_has_it() {
        use super::super::super::app::{App, next_request, recording_host};
        use super::super::{Market, Tab};
        for (version, method) in [("2.61.2", "connectorSignIn"), (CONNECTOR_PAGE_SINCE, "connectorDetails")] {
            let (base, mut requests) = recording_host().await;
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
            app.host_version = version.into();
            app.plugins.0 = vec![json!({"id": "linear", "name": "Linear", "auth": "signedOut", "keys": []})];
            app.overlays.push(Overlay::Market(Box::new(Market {
                tab: Tab::Connectors,
                query: Editor::default(),
                searched: Some(String::new()),
                registry: vec![],
                next: None,
                skills: None,
                loading: false,
                cursor: 0,
                error: None,
            })));
            app.on_key(KeyEvent::from(KeyCode::Enter));
            let sent = next_request(&mut requests).await;
            assert!(sent.starts_with(&format!("POST /api/{method}")), "{version}: {sent}");
            let page = app.overlays.iter().any(|o| matches!(o, Overlay::Connector(_)));
            assert_eq!(page, method == "connectorDetails", "{version}");
        }
    }

    #[tokio::test]
    async fn an_older_check_answering_last_keeps_the_newer_result() {
        let mut app = test_app();
        app.open_connector(&json!({"id": "c1", "name": "Linear"}));
        app.load_connector("c1");
        app.connector_loaded(
            "c1",
            2,
            Ok(&json!({"id": "c1", "name": "Linear", "tools": [{"name": "a"}], "error": null})),
        );
        app.connector_loaded("c1", 1, Err("connection refused"));
        let Some(Overlay::Connector(p)) = app.overlays.last() else { panic!("the page is open") };
        assert!(p.page["error"].is_null(), "the old failure doesn't come back: {}", p.page);
        assert_eq!(p.page["tools"][0]["name"], "a");
    }

    #[tokio::test]
    async fn removing_from_the_page_asks_first_and_closes_it() {
        let mut app = test_app();
        app.open_connector(&json!({"id": "c1", "name": "Linear"}));
        app.on_key(KeyEvent::from(KeyCode::Char('x')));
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.overlays.is_empty(), "the page closes with its connector");
    }
}
