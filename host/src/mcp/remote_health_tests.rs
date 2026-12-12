use super::*;
use crate::LockExt;
use axum::{Json, Router, http::StatusCode, routing};
use std::sync::{Arc, Mutex};

/// A server that refuses the saved key (as `https://mcp.posthog.com/mcp` did): the bridge tells the host once, and
/// tells it again only when the server takes a key after all.
#[tokio::test]
async fn a_refused_key_is_reported_once_and_a_working_one_clears_it() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let url = format!("http://{address}/mcp?key=test-private-query");
    let reports = Arc::new(Mutex::new(Vec::<Value>::new()));
    let heard = reports.clone();
    let accepts = Arc::new(Mutex::new(false));
    let accepting = accepts.clone();
    let recorded = reports.clone();
    let app = Router::new()
        // Says what it has recorded, as the host does: the last state the bridge told it.
        .route(
            "/api/connectorTarget",
            routing::post(move || {
                let health = recorded.locked().last().map_or(Value::Null, |r| r["state"].clone());
                let target = json!({"url": url, "connectorUrl": url, "authRevision": "r1", "health": health,
                                    "headers": {"Authorization": "Bearer test-private-key"}});
                async move { Json(target) }
            }),
        )
        .route(
            "/api/connectorHealth",
            routing::post(move |Json(body): Json<Value>| async move {
                heard.locked().push(body);
                Json(json!({}))
            }),
        )
        .route(
            "/mcp",
            routing::post(move || {
                let ok = *accepting.locked();
                async move {
                    if ok {
                        (StatusCode::OK, Json(json!({"jsonrpc": "2.0", "id": 1, "result": {}})))
                    } else {
                        (StatusCode::UNAUTHORIZED, Json(json!({})))
                    }
                }
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let remote = Remote::new(address.port(), "fixture".into(), "remote".into());
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let settle = || tokio::time::sleep(Duration::from_millis(200));

    for _ in 0..2 {
        let mut session = None;
        let sent = remote.forward(&message, &mut session).await.map(Option::unwrap_or_default);
        assert!(sent.as_ref().is_err_and(|e| e.to_string().contains("401")), "the agent hears the 401");
        remote.report(&sent);
        settle().await;
    }
    let told = reports.locked().clone();
    assert_eq!(told, [json!({"id": "remote", "authRevision": "r1", "state": "rejected", "status": 401})], "once");
    assert!(!told[0].to_string().contains("test-private"), "no key or query reaches the report");

    *accepts.locked() = true;
    let mut session = None;
    let sent = remote.forward(&message, &mut session).await.map(Option::unwrap_or_default);
    remote.report(&sent);
    settle().await;
    assert_eq!(reports.locked().last().unwrap()["state"], "ok", "the working key clears it");
    server.abort();
    let _ = server.await;
}
