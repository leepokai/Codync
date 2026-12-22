//! The host's port answers from the moment it is bound. Until the API is ready (store, bots, network), `/health` gets
//! `503` and `{"starting": true}`, so a client tells a host that is still starting from one that doesn't answer (#813: a
//! computer with many bots took longer than the desktop app waited). Every other request waits for the API, so a call
//! made across a restart is answered late, never refused. That can't be left to the callers: an agent an update left
//! running still calls through the earlier version's `codync-host mcp`.

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::SetOnce;
use tower::ServiceExt;

/// The router served from the start; `ready` hands it the API, for the requests that waited and every later one.
#[derive(Clone, Default)]
pub struct Startup(Arc<SetOnce<Router>>);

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

    async fn answer(self, request: Request) -> Response {
        if !self.0.initialized() && request.uri().path() == "/health" {
            return (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({ "starting": true }))).into_response();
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
    use std::future::ready;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::time::Duration;

    async fn serve(startup: &Startup) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind a free port");
        let url = format!("http://{}", listener.local_addr().expect("a bound address"));
        let app = startup.router().into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        url
    }

    #[tokio::test]
    async fn a_starting_host_answers_health_with_starting() {
        let startup = Startup::default();
        let url = serve(&startup).await;
        let res = reqwest::get(format!("{url}/health?app=true")).await.expect("an answer while starting");
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: serde_json::Value = res.json().await.expect("a JSON body");
        assert_eq!(body, json!({ "starting": true }));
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
        tokio::time::timeout(Duration::from_secs(10), async {
            while Arc::strong_count(&startup.0) > held {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the call is dropped with its connection");
        let made = Arc::new(AtomicUsize::new(0));
        let count = made.clone();
        let send = post(move || ready(count.fetch_add(1, Relaxed).to_string()));
        startup.ready(Router::new().route("/api/send", send));
        assert_eq!(call().send().await.expect("an answer once ready").status(), StatusCode::OK);
        assert_eq!(made.load(Relaxed), 1, "the call given up on was made too");
    }

    #[tokio::test]
    async fn a_ready_host_answers_from_its_api_with_the_peer_address() {
        let startup = Startup::default();
        let url = serve(&startup).await;
        let peer = |axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>| async move {
            peer.ip().to_string()
        };
        startup.ready(Router::new().route("/health", get(peer)));
        let res = reqwest::get(format!("{url}/health")).await.expect("an answer once ready");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.text().await.expect("a body"), "127.0.0.1");
        let missing = reqwest::get(format!("{url}/nowhere")).await.expect("an answer once ready");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
