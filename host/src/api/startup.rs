//! The host's port answers from the moment it is bound: until the API is ready (store, bots, network), every request
//! gets `503`, and `/health` says `{"starting": true}`, so a client tells a host that is still starting from one that
//! doesn't answer (#813: a computer with many bots took longer than the desktop app waited).

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use std::sync::{Arc, OnceLock};
use tower::ServiceExt;

/// The router served while the host starts; `ready` hands every later request to the API.
#[derive(Clone, Default)]
pub struct Startup(Arc<OnceLock<Router>>);

impl Startup {
    /// What the listener serves: the API once ready, the starting answer until then.
    pub fn router(&self) -> Router {
        let gate = self.clone();
        Router::new().fallback(move |request: Request| {
            let gate = gate.clone();
            async move { gate.answer(request).await }
        })
    }

    /// The API is ready: every request from now on goes to `api`.
    pub fn ready(&self, api: Router) {
        if self.0.set(api).is_err() {
            tracing::warn!("the host's API was made ready twice");
        }
    }

    async fn answer(&self, request: Request) -> Response {
        match self.0.get() {
            Some(api) => match api.clone().oneshot(request).await {
                Ok(response) => response,
                Err(never) => match never {},
            },
            None if request.uri().path() == "/health" => {
                (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({ "starting": true }))).into_response()
            }
            None => (StatusCode::SERVICE_UNAVAILABLE, "the host is starting").into_response(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;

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
        let other = reqwest::get(format!("{url}/events")).await.expect("an answer while starting");
        assert_eq!(other.status(), StatusCode::SERVICE_UNAVAILABLE);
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
