//! The host's port answers from the moment it is bound. Until the API is ready (store, bots, network), `/health` gets
//! `503` and `{"starting": true}`, so a client tells a host that is still starting from one that doesn't answer (#813: a
//! computer with many bots took longer than the desktop app waited). Every other request waits for the API, so a call
//! made across a restart is answered late, never refused. That can't be left to the callers: an agent an update left
//! running still calls through the earlier version's `codync-host mcp`.
//!
//! Bringing a large database up to date can outlast the 30 s in which an updater of 2.64.3 or older wants the new host's
//! version from `/health`, or it puts the old one back. So a host still at it [`HELD`] after it came up answers with it, and
//! `starting` beside it. Up to then a failed upgrade ends the host while the updater can still go back.

use super::http::is_loopback;
use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::SetOnce;
use tower::ServiceExt;

/// The router served from the start; `ready` hands it the API, for the requests that waited and every later one.
#[derive(Clone, Default)]
pub struct Startup(Arc<SetOnce<Router>>, Arc<OnceLock<Upgrade>>);

/// How long a host that upgrades is up before `/health` answers for it: half of what those updaters wait.
const HELD: Duration = Duration::from_secs(15);

/// This run of the host, `process` in a `starting` answer: the updater tells a host that is slow from one that ends on the
/// way and is started again (`update::install::runs`).
static PROCESS: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());

/// The database is being brought up to date.
struct Upgrade {
    since: Instant,
    computer: String,
}

impl Startup {
    /// What the listener serves: the API, once it is ready.
    pub fn router(&self) -> Router {
        let gate = self.clone();
        Router::new().fallback(move |request: Request| gate.clone().answer(request))
    }

    /// The API is ready: every request goes to `api`, those that waited for it too.
    pub fn ready(&self, api: Router) {
        if self.0.set(api).is_err() {
            tracing::warn!("the host's API was made ready twice");
        }
    }

    /// This host, on computer `computer` and up since `since`, brings the database of the one before up to date.
    pub fn upgrading(&self, computer: String, since: Instant) {
        let _ = self.1.set(Upgrade { since, computer });
    }

    /// What an updater reads of a host whose upgrade takes long. The desktop app (`?app=true`) waits for `starting`.
    fn long_upgrade(&self, request: &Request) -> Option<Value> {
        let upgrade = self.1.get().filter(|upgrade| upgrade.since.elapsed() >= HELD)?;
        if request.uri().query().is_some_and(|query| query.contains("app=true")) {
            return None;
        }
        let mut health = json!({
            "ok": true, "starting": true, "process": *PROCESS,
            "computerId": upgrade.computer, "version": env!("CARGO_PKG_VERSION"),
        });
        let peer = request.extensions().get::<ConnectInfo<SocketAddr>>();
        if peer.is_some_and(|ConnectInfo(peer)| is_loopback(peer.ip())) {
            health["binaryHash"] = json!(crate::service::binary_identity().map(|(_, hash)| hash));
        }
        Some(health)
    }

    async fn answer(self, request: Request) -> Response {
        if !self.0.initialized() && request.uri().path() == "/health" {
            if let Some(health) = self.long_upgrade(&request) {
                return axum::Json(health).into_response();
            }
            return (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({ "starting": true, "process": *PROCESS })))
                .into_response();
        }
        // A caller that hangs up meanwhile drops this: what it asked for is never done behind its back.
        let api = self.0.wait().await.clone();
        let Ok(response) = api.oneshot(request).await;
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::{get, post};
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn serve(startup: &Startup) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind a free port");
        let url = format!("http://{}", listener.local_addr().expect("a bound address"));
        let app = startup.router().into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        url
    }

    #[tokio::test]
    async fn a_starting_host_answers_health_with_starting() {
        let startup = Startup::default();
        let url = serve(&startup).await;
        let res = reqwest::get(format!("{url}/health?app=true")).await.expect("an answer while starting");
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: Value = res.json().await.expect("a JSON body");
        assert_eq!(body, json!({ "starting": true, "process": *PROCESS }));
    }

    /// The updater of an older host gives up after 30 s, and puts that host back.
    #[tokio::test]
    async fn an_updater_hears_from_a_host_whose_upgrade_takes_long() {
        let health = async |since: Instant, query: &str| {
            let startup = Startup::default();
            startup.upgrading("mac".to_owned(), since);
            let url = serve(&startup).await;
            reqwest::get(format!("{url}/health{query}")).await.expect("an answer")
        };
        let short = health(Instant::now(), "").await;
        assert_eq!(short.status(), StatusCode::SERVICE_UNAVAILABLE, "it may still fail");
        let long = Instant::now().checked_sub(HELD).expect("up for longer");
        let app = health(long, "?app=true").await;
        assert_eq!(app.status(), StatusCode::SERVICE_UNAVAILABLE, "the app waits for `starting`");
        let res = health(long, "").await;
        assert_eq!(res.status(), StatusCode::OK);
        let body: Value = res.json().await.expect("a JSON body");
        assert_eq!((&body["computerId"], &body["version"]), (&json!("mac"), &json!(env!("CARGO_PKG_VERSION"))));
        assert!(body["starting"] == true && body.get("binaryHash").is_some(), "{body}");
        assert_eq!(body["process"], *PROCESS, "the same host as the one that answered 503");
    }

    #[tokio::test]
    async fn a_call_made_while_the_host_starts_waits_for_the_apis_answer() {
        let startup = Startup::default();
        let call = Request::post("/api/send").body(Body::empty()).expect("a request");
        let mut call = std::pin::pin!(startup.router().oneshot(call));
        assert!(futures::poll!(&mut call).is_pending(), "answered before the API was ready");
        startup.ready(Router::new().route("/api/send", post(|| async { "sent" })));
        let Ok(res) = call.await;
        assert_eq!(res.status(), StatusCode::OK);
    }

    /// Its caller was told nothing came of it, or makes it again: the first one must not be done as well.
    #[tokio::test]
    async fn a_call_given_up_on_while_the_host_starts_is_never_made() {
        let startup = Startup::default();
        let url = serve(&startup).await;
        let held = Arc::strong_count(&startup.0);
        let call = || reqwest::Client::new().post(format!("{url}/api/send")).json(&json!({"text": "hi"}));
        let given_up = call().timeout(Duration::from_millis(200)).send().await.expect_err("no answer in time");
        assert!(given_up.is_timeout(), "{given_up}");
        // The host learns of it when the connection closes.
        let dropped = async || Arc::strong_count(&startup.0) <= held;
        common::eventually("the call is dropped with its connection", Duration::from_secs(10), dropped).await;
        let made = Arc::new(AtomicUsize::new(0));
        let send = post(move || async move { made.fetch_add(1, Ordering::Relaxed).to_string() });
        startup.ready(Router::new().route("/api/send", send));
        let made_before = call().send().await.expect("an answer once ready").text().await.expect("a body");
        assert_eq!(made_before, "0", "the call given up on was made too");
    }

    #[tokio::test]
    async fn a_ready_host_answers_from_its_api_with_the_peer_address() {
        let startup = Startup::default();
        let url = serve(&startup).await;
        let peer = |ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.ip().to_string() };
        startup.ready(Router::new().route("/health", get(peer)));
        let res = reqwest::get(format!("{url}/health")).await.expect("an answer once ready");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.text().await.expect("a body"), "127.0.0.1");
        let missing = reqwest::get(format!("{url}/nowhere")).await.expect("an answer once ready");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
