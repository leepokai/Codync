//! HTTP routes: bearer-token checks for this computer's apps, SSE streams, the channel
//! upgrade, OAuth callbacks and local routine webhooks.

use super::devices::Caller;
use super::{dispatch, error_status, events_stream, term_events};
use crate::hub::Hub;
use crate::remote::crypto;
use crate::{market, usage};
use axum::body::Bytes;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::{Stream, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub fn router(hub: Arc<Hub>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/hooks/routines/{id}", post(routine_hook))
        .route("/hooks/workflows/{id}", post(workflow_hook))
        .route("/events", get(events))
        .route("/api/{method}", post(command))
        .route("/api/setIcon", post(icon_command).layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/term/{id}", get(term_stream))
        .route("/ingest/statusline", post(statusline))
        .route("/channel", get(channel))
        .route("/oauth/callback", get(oauth_callback))
        .with_state(hub)
}

async fn icon_command(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    if !authorized(&hub, &headers, peer) {
        return Err(unauthorized());
    }
    dispatch(&hub, &Caller::Local, "setIcon", body).await.map(Json).map_err(|e| {
        let (status, message) = error_status(&e);
        ApiError(status, message)
    })
}

/// Loopback, also as an IPv4-mapped IPv6 address (`::ffff:127.0.0.1` under `--bind ::`).
fn is_loopback(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// The bearer token only works from this computer; phones use the E2E channel.
fn authorized(hub: &Hub, headers: &HeaderMap, peer: SocketAddr) -> bool {
    let given = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    let local = is_loopback(peer.ip());
    let ok = local && crypto::ct_eq(given.as_bytes(), hub.token.as_bytes());
    // A sandboxed session's token is checked on its own (`sandbox_grant`).
    if local
        && !ok
        && !given.is_empty()
        && crate::sandbox::check_token(&hub.token, given).is_none()
        && super::agent_scope::bot_of(hub, given).is_none()
    {
        report_rejected_token(hub);
    }
    ok
}

/// The grant of a sandboxed session's token (`sandbox::token_for`), from this computer only.
fn sandbox_grant(hub: &Hub, headers: &HeaderMap, peer: SocketAddr) -> Option<crate::sandbox::Grant> {
    let given = headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?;
    is_loopback(peer.ip()).then(|| crate::sandbox::check_token(&hub.token, given)).flatten()
}

/// `body` for `method` called with a sandboxed session's `grant`: only the calls its servers make, always as that
/// session.
fn scoped(hub: &Hub, grant: &crate::sandbox::Grant, method: &str, mut body: Value) -> Result<Value, ApiError> {
    if !grant.allows(method) {
        return Err(ApiError(StatusCode::FORBIDDEN, format!("a sandboxed session can't call {method}")));
    }
    if body.is_null() {
        body = json!({});
    }
    // Scoped mode holds a bot's sandboxed session to the same allowlist as its unsandboxed servers. A mode that can't
    // be read counts as on. Plan and app threads keep their own grants (documented).
    if grant.kind == crate::sandbox::GrantKind::Bot
        && crate::api::agent_scope::enabled(&hub.store).unwrap_or(true)
        && !crate::api::agent_scope::allows_call(method, &body)
    {
        return Err(ApiError(StatusCode::FORBIDDEN, format!("scoped mode: a bot's session can't call {method}")));
    }
    let Some(fields) = body.as_object_mut() else {
        return Err(ApiError(StatusCode::BAD_REQUEST, "expected a JSON object".into()));
    };
    if crate::sandbox::Grant::names_connector(method) {
        let id = fields.get("id").and_then(Value::as_str).unwrap_or_default();
        let bot = hub.store.bot(&grant.bot).ok().flatten().filter(|row| !row.deleted);
        if !bot.is_some_and(|row| row.config.connectors.iter().any(|own| own == id)) {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                "a sandboxed session can't use a connector its bot lacks".into(),
            ));
        }
    }
    fields.insert("botId".into(), grant.bot.clone().into());
    Ok(body)
}

/// A program on this computer sent a token this host doesn't hold: most often another user's Codync on the same
/// port (`local_token_rejected`), whose terminal UI showed only "invalid token". Once per host run.
fn report_rejected_token(hub: &Hub) {
    static REPORTED: AtomicBool = AtomicBool::new(false);
    if !REPORTED.swap(true, Ordering::Relaxed) {
        crate::analytics::capture(hub, crate::analytics::Event::LocalTokenRejected, serde_json::Map::new());
    }
}

/// Who a `POST /api/<method>` bearer is: the operator, or (scoped mode, loopback) one bot's token. The operator
/// token is tried first, so nothing changes while scoped mode is off. Other routes accept the operator only.
fn caller_of(hub: &Hub, headers: &HeaderMap, peer: SocketAddr) -> Option<Caller> {
    if authorized(hub, headers, peer) {
        return Some(Caller::Local);
    }
    let given = headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?;
    if !is_loopback(peer.ip()) {
        return None;
    }
    super::agent_scope::bot_of(hub, given).map(|bot| Caller::Agent { bot })
}

fn unauthorized() -> ApiError {
    ApiError(StatusCode::UNAUTHORIZED, "invalid token".into())
}

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

#[derive(Default, Deserialize)]
struct HealthQuery {
    /// Sent by the desktop app's own poll: it's open to carry out an update request.
    #[serde(default)]
    app: bool,
}

/// `GET /health`, open to the network. Where the binary lives (a path with the user's name) and whether a restart would
/// cut work off (`busy`) are for this computer's updater and desktop app only.
async fn health(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HealthQuery>,
) -> Json<Value> {
    let mut health = json!({
        "ok": true,
        "hostId": hub.host_id,
        "computerId": hub.identity.computer_id(),
        "version": env!("CARGO_PKG_VERSION"),
        "environment": crate::environment::Environment::current().name(),
    });
    if is_loopback(peer.ip()) {
        if q.app {
            crate::update::note_app_poll();
        }
        let binary = crate::service::binary_identity();
        health["binaryPath"] = json!(binary.map(|(path, _)| path));
        health["binaryHash"] = json!(binary.map(|(_, hash)| hash));
        health["busy"] = hub.cut_off().is_some().into();
        health["updateRequested"] = crate::update::app_requested().into();
    }
    Json(health)
}

/// The login the status line's session runs on: a login profile, or with none the default login.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatuslineFrom {
    login_profile: Option<String>,
}

async fn statusline(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(from): Query<StatuslineFrom>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    if !authorized(&hub, &headers, peer) {
        return StatusCode::UNAUTHORIZED;
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else {
        return StatusCode::BAD_REQUEST;
    };
    usage::ingest_statusline(&hub, from.login_profile.as_deref(), &body);
    StatusCode::NO_CONTENT
}

async fn command(
    State(hub): State<Arc<Hub>>,
    Path(method): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    // The token is checked before the body is even looked at.
    let (caller, sandboxed) = match caller_of(&hub, &headers, peer) {
        Some(caller) => (caller, None),
        None => (Caller::Local, Some(sandbox_grant(&hub, &headers, peer).ok_or_else(unauthorized)?)),
    };
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")))?
    };
    let body = match sandboxed {
        Some(grant) => scoped(&hub, &grant, &method, body)?,
        None => body,
    };
    dispatch(&hub, &caller, &method, body).await.map(Json).map_err(|e| {
        let (status, message) = error_status(&e);
        ApiError(status, message)
    })
}

#[derive(Deserialize)]
struct OAuthCallback {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// `GET /oauth/callback`: where a connector's sign-in page returns when the browser runs on
/// this computer. No bearer token: the one-time `state` (and the host-held PKCE verifier) authenticate.
async fn oauth_callback(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<OAuthCallback>,
) -> Response {
    if !is_loopback(peer.ip()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let error = q.error_description.or(q.error);
    let result =
        market::oauth::finish(&hub.store, q.state.as_deref().unwrap_or_default(), q.code.as_deref(), error.as_deref())
            .await;
    // interface-text-ok: a page in the browser, which knows no app's language
    let (title, detail) = match &result {
        Ok(c) => (format!("{} is connected", c.name), "You can close this tab and go back to Codync.".to_owned()),
        Err(e) => ("Sign-in didn't finish".to_owned(), format!("{e:#}")),
    };
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    axum::response::Html(format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Codync</title>\
         <body style=\"font:16px system-ui;margin:20vh auto;max-width:28em;padding:0 16px;text-align:center\">\
         <h2>{}</h2><p>{}</p></body>",
        escape(&title),
        escape(&detail)
    ))
    .into_response()
}

#[derive(Deserialize)]
struct ChannelQuery {
    v: Option<u32>,
}

/// `GET /channel?v=1`: the direct E2E channel. No bearer token: the handshake authenticates.
async fn channel(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<ChannelQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if q.v != Some(1) {
        return (StatusCode::UPGRADE_REQUIRED, Json(json!({"error": {"code": "upgradeRequired"}}))).into_response();
    }
    ws.max_message_size(crate::remote::channel::MAX_WS_MESSAGE)
        .on_upgrade(move |socket| crate::remote::channel::serve_direct(hub, socket, peer.ip()))
}

async fn term_stream(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    if !authorized(&hub, &headers, peer) {
        return Err(unauthorized());
    }
    let events =
        term_events(&hub, &id).ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "that terminal is gone".into()))?;
    let events = events.map(|v| Ok(Event::default().data(v.to_string())));
    Ok(Sse::new(events).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

#[derive(Deserialize)]
struct EventsQuery {
    since: Option<i64>,
    client: Option<String>,
}

async fn events(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    if !authorized(&hub, &headers, peer) {
        return Err(unauthorized());
    }
    let events = events_stream(&hub, q.since.unwrap_or(0), q.client.as_deref(), &Caller::Local)
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    let events = events.map(|v| Ok(Event::default().data(v.to_string())));
    Ok(Sse::new(events).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

/// A scoped webhook credential authorizes only firing its own routine.
/// `POST /hooks/routines/:id`: a webhook delivery made on this computer (the public one
/// arrives through the relay, `remote::relay`). Same checks and answers either way.
async fn routine_hook(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    use crate::routines::hooks::MAX_BODY;
    if body.len() > MAX_BODY {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "event too large".into()));
    }
    let headers =
        headers.iter().filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned()))).collect();
    hub.routines.receive(&hub, &id, &headers, &body).map(Json).map_err(ApiError::from)
}

async fn workflow_hook(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    use crate::routines::hooks::MAX_BODY;
    if body.len() > MAX_BODY {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "event too large".into()));
    }
    let headers =
        headers.iter().filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned()))).collect();
    crate::workflows::receive_hook(&hub, &id, &headers, &body).map(Json).map_err(ApiError::from)
}

impl From<crate::routines::hooks::Refused> for ApiError {
    fn from(error: crate::routines::hooks::Refused) -> Self {
        use crate::routines::hooks::Refused;
        let status = match error {
            Refused::Unauthorized => StatusCode::UNAUTHORIZED,
            Refused::Paused | Refused::Busy => StatusCode::CONFLICT,
            Refused::Invalid(_) => StatusCode::BAD_REQUEST,
        };
        Self(status, error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_threads_token_reaches_the_host_only_as_that_thread() {
        use crate::sandbox::{Grant, GrantKind};
        let (hub, dir) = temp_hub();
        let scoped = |grant: &Grant, method: &str, body| scoped(&hub, grant, method, body);
        let grant = Grant { bot: "thread-1".into(), kind: GrantKind::App };
        for method in ["agentCall", "networkHook", "manageCall", "updateBot", "setAccessRules", "setBotSandbox"] {
            let refused = scoped(&grant, method, json!({})).err().map(|e| e.0);
            assert_eq!(refused, Some(StatusCode::FORBIDDEN), "{method}");
        }
        let body = scoped(&grant, "chatCall", json!({"botId": "b1", "name": "send_message"})).ok().unwrap();
        assert_eq!(body["botId"], "thread-1", "never as another bot");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_sandboxed_bots_token_reaches_its_own_connectors_only_and_never_its_settings() {
        use crate::sandbox::{Grant, GrantKind};
        let (hub, dir) = temp_hub();
        let mut bot = crate::chat::calls::context::tests::bot("b1", "Mika", "/tmp");
        bot.connectors = vec!["mine".into()];
        hub.store.save_bot(&bot).expect("saved");
        let grant = Grant { bot: "b1".into(), kind: GrantKind::Bot };
        let status = |method: &str, body| scoped(&hub, &grant, method, body).err().map(|e| e.0);
        for method in ["connectorRuntime", "connectorTarget", "connectorHealth", "connectorFailed", "connectorRan"] {
            assert_eq!(status(method, json!({"id": "mine"})), None, "{method}");
            assert_eq!(status(method, json!({"id": "another"})), Some(StatusCode::FORBIDDEN), "{method}");
            assert_eq!(status(method, json!({})), Some(StatusCode::FORBIDDEN), "{method}");
        }
        for method in ["setBotSandbox", "updateBot", "createBot", "deleteBot", "startDevServer", "setAgentEnv", "send"]
        {
            assert_eq!(status(method, json!({})), Some(StatusCode::FORBIDDEN), "{method}");
        }
        assert_eq!(status("manageCall", json!({"name": "list_team"})), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scoped_mode_holds_a_sandboxed_bots_token_to_the_allowlist() {
        use crate::sandbox::{Grant, GrantKind};
        let (hub, dir) = temp_hub();
        let grant = Grant { bot: "b1".into(), kind: GrantKind::Bot };
        let status = |method: &str, body| scoped(&hub, &grant, method, body).err().map(|e| e.0);
        assert_eq!(status("chatCall", json!({"name": "add_task"})), None, "off: as on dev");
        crate::api::agent_scope::set_enabled(&hub.store, true).expect("on");
        assert_eq!(status("chatCall", json!({"name": "add_task"})), Some(StatusCode::FORBIDDEN));
        assert_eq!(status("chatCall", json!({"name": "send_file"})), Some(StatusCode::FORBIDDEN));
        assert_eq!(status("routineCall", json!({"name": "list_routines"})), Some(StatusCode::FORBIDDEN));
        assert_eq!(status("manageCall", json!({"name": "list_team"})), Some(StatusCode::FORBIDDEN));
        assert_eq!(status("chatCall", json!({"name": "send_message"})), None);
        assert_eq!(status("awaitAction", json!({"callId": "c"})), None);
        let app = Grant { bot: "t1".into(), kind: GrantKind::App };
        assert!(scoped(&hub, &app, "teamCall", json!({"name": "list_bots"})).is_ok(), "app threads keep their grant");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A hub on an in-memory store, with its identity in a temp folder the test removes.
    fn temp_hub() -> (Arc<Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-http-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let hub = Hub::new(
            crate::store::Store::open(std::path::Path::new(":memory:")).expect("store"),
            "test".into(),
            crate::remote::identity::Identity::load_or_create(&dir).expect("identity"),
            "test".into(),
            19222,
        );
        (hub, dir)
    }

    #[test]
    fn phone_streams_hold_pushes_until_the_last_one_closes() {
        let (hub, dir) = temp_hub();
        let desktop = events_stream(&hub, 0, Some("macos"), &Caller::Local).expect("desktop events");
        assert!(!hub.phone_connected());
        let android = events_stream(&hub, 0, Some("android"), &Caller::Local).expect("Android events");
        let ios = events_stream(&hub, 0, Some("ios"), &Caller::Local).expect("iOS events");
        assert!(hub.phone_connected());
        drop(android);
        assert!(hub.phone_connected(), "the iPhone remains connected");
        drop(ios);
        assert!(!hub.phone_connected(), "desktop streams do not hold phone alerts");
        drop(desktop);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn health_keeps_the_binary_and_busy_state_on_this_computer() {
        let (hub, dir) = temp_hub();
        let at = |addr: &str| ConnectInfo(addr.parse::<SocketAddr>().expect("address"));
        let lan = health(State(hub.clone()), at("192.168.1.20:50000"), Query(HealthQuery::default())).await.0;
        assert!(lan["computerId"].is_string());
        for key in ["binaryPath", "binaryHash", "busy", "updateRequested"] {
            assert!(lan.get(key).is_none(), "{key} reached the network");
        }
        let local = health(State(hub), at("[::ffff:127.0.0.1]:50000"), Query(HealthQuery::default())).await.0;
        assert_eq!(local["busy"], false);
        assert!(local["updateRequested"].is_null(), "nobody asked this computer to update");
        assert!(local.get("binaryPath").is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_loopback_counts_as_this_computer() {
        let ip = |s: &str| s.parse::<IpAddr>().expect("test addresses are valid");
        assert!(is_loopback(ip("127.0.0.1")));
        assert!(is_loopback(ip("::1")));
        assert!(is_loopback(ip("::ffff:127.0.0.1")), "IPv4 loopback seen through `--bind ::`");
        assert!(!is_loopback(ip("192.168.1.20")));
        assert!(!is_loopback(ip("::ffff:192.168.1.20")));
        assert!(!is_loopback(ip("100.101.102.103")));
    }

    fn bearer(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("authorization", format!("Bearer {token}").parse().expect("header"));
        headers
    }

    #[test]
    fn the_api_tells_the_operator_from_a_scoped_bot() {
        use crate::api::agent_scope::{set_enabled, token_for, token_of};
        let (hub, dir) = super::super::agent_scope::tests::hub_with("synthetic-operator-token");
        let peer = |addr: &str| addr.parse::<SocketAddr>().expect("address");
        let local = peer("127.0.0.1:50000");
        assert!(matches!(caller_of(&hub, &bearer(&hub.token), local), Some(Caller::Local)));
        assert!(token_of(&hub, "a").is_err(), "no epoch while off");
        assert!(
            caller_of(&hub, &bearer(&token_for(&hub.token, "synthetic-epoch", "a", 0)), local).is_none(),
            "off by default"
        );
        set_enabled(&hub.store, true).expect("on");
        let agent = token_of(&hub, "a").expect("token");
        assert!(matches!(caller_of(&hub, &bearer(&agent), local), Some(Caller::Agent { bot }) if bot == "a"));
        assert!(
            matches!(caller_of(&hub, &bearer(&hub.token), local), Some(Caller::Local)),
            "the operator is unchanged"
        );
        assert!(caller_of(&hub, &bearer(&agent), peer("192.0.2.20:50000")).is_none(), "loopback only");
        assert!(caller_of(&hub, &bearer("a.forged"), local).is_none());
        assert!(caller_of(&hub, &HeaderMap::new(), local).is_none(), "missing credentials");
        assert!(!authorized(&hub, &bearer(&agent), local), "streams, terminals and icons are the operator's alone");
        let _ = std::fs::remove_dir_all(dir);
    }
}
