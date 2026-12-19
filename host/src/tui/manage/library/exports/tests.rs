use super::*;
use crate::LockExt;
use crate::chat::files::digest_hex;
use crate::tui::app::{Msg, Overlay};
use crate::tui::net::Client;
use axum::{Json, Router, http::StatusCode, routing::post};
use base64::Engine as _;
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::timeout;

struct Host {
    report: Vec<u8>,
    title: &'static str,
    rev: i64,
    denied: bool,
    reads: usize,
}

impl Host {
    fn artifact(&self) -> Value {
        json!({
            "id": "report", "botId": "bot", "title": self.title, "size": self.report.len(),
            "sha256": digest_hex(&Sha256::digest(&self.report)), "rev": self.rev,
            "updatedAt": self.rev, "createdAt": 1
        })
    }
}

struct Fixture {
    app: App,
    messages: UnboundedReceiver<Msg>,
    analytics: UnboundedReceiver<Value>,
    host: Arc<Mutex<Host>>,
    server: tokio::task::JoinHandle<()>,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

impl Fixture {
    async fn start() -> Self {
        let host = Arc::new(Mutex::new(Host {
            report: b"<p>Original</p>".to_vec(),
            title: "Report",
            rev: 30,
            denied: false,
            reads: 0,
        }));
        let reading = Arc::clone(&host);
        let listing = Arc::clone(&host);
        let (track, analytics) = unbounded_channel();
        let router = Router::new()
            .route("/api/hello", post(|| async { Json(json!({"hostId": "host", "version": "2.63.0"})) }))
            .route("/api/library", post(move || async move {
                Json(json!({"items": [{"kind": "artifact", "artifact": listing.locked().artifact()}]}))
            }))
            .route("/api/readArtifact", post(move |Json(body): Json<Value>| async move {
                assert_eq!(body, json!({"botId": "bot", "artifactId": "report", "offset": 0}));
                let mut host = reading.locked();
                host.reads += 1;
                if host.denied {
                    return (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid token"})));
                }
                (StatusCode::OK, Json(json!({
                    "artifact": host.artifact(), "size": host.report.len(), "hostId": "host", "computerId": "computer",
                    "data": base64::engine::general_purpose::STANDARD.encode(&host.report),
                })))
            }))
            .route("/api/track", post(move |Json(body): Json<Value>| async move {
                track.send(body).unwrap();
                Json(json!({}))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let (tx, messages) = unbounded_channel();
        let dir = std::env::temp_dir().join(format!("codync-tui-export-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let mut client = Client::new(&url, Some("fixture"));
        client.artifact_export_dir = Some(dir.clone());
        let mut app = App::new(client, tx, url);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "bot", "name": "Reports"}})));
        app.selected = Some("bot".into());
        let mut fixture = Self { app, messages, analytics, host, server, dir };
        fixture.connect("host", "computer");
        fixture.app.open_library();
        fixture
            .until(|app| matches!(app.overlays.last(), Some(Overlay::Library(library)) if library.items.is_some()))
            .await;
        fixture
    }

    fn connect(&mut self, host: &str, computer: &str) {
        let receipts = self.app.send_receipts.clone();
        let (connection, _) = receipts.begin_request();
        self.app.on_msg(Msg::Online);
        self.app.on_msg(Msg::Connected { since: 30, connection, send_receipts: receipts });
        self.app.on_msg(Msg::Event(json!({
            "type": "hello", "hostId": host, "computerId": computer, "rev": 40, "catchUp": 0
        })));
    }

    fn disconnect(&mut self) {
        self.app.send_receipts.invalidate_connection();
        self.app.on_msg(Msg::Disconnected { since: 30 });
    }

    async fn until(&mut self, predicate: impl Fn(&App) -> bool) {
        timeout(Duration::from_secs(5), async {
            while !predicate(&self.app) {
                self.app.on_msg(self.messages.recv().await.unwrap());
            }
        })
        .await
        .unwrap();
    }

    async fn export(&mut self, key: KeyCode) {
        self.app.on_key(KeyEvent::from(key));
        assert!(self.app.download.is_some(), "the key started the artifact export");
        self.until(|app| app.download.is_none()).await;
    }

    fn bytes(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.dir.join(path)).unwrap()
    }

    fn expect_withheld(&mut self) {
        self.app.on_key(KeyEvent::from(KeyCode::Char('f')));
        assert!(self.app.download.is_none());
        assert_eq!(self.app.hint.as_ref().map(|(hint, _)| hint.as_str()), Some(CONNECT_TO_OPEN));
    }
}

#[tokio::test]
async fn offline_library_keys_save_and_open_a_report_without_reading_the_host_again() {
    let mut f = Fixture::start().await;
    f.export(KeyCode::Char('f')).await;
    assert_eq!(f.bytes("Report.html"), b"<p>Original</p>");
    f.disconnect();

    f.app.on_key(KeyEvent::from(KeyCode::Esc));
    f.app.open_library();
    f.export(KeyCode::Char('f')).await;
    f.export(KeyCode::Enter).await;
    assert_eq!(f.bytes("Report (2).html"), b"<p>Original</p>", "offline Save keeps the Downloads destination");
    assert_eq!(f.bytes("browser/Report.html"), b"<p>Original</p>", "offline Open stages the same HTML for the browser");
    assert_eq!(f.host.locked().reads, 1, "only the original online load called readArtifact");

    f.connect("host", "computer");
    for _ in 0..2 {
        let event = timeout(Duration::from_secs(5), async {
            loop {
                let event = f.analytics.recv().await.unwrap();
                if event["event"] == "artifact_offline_export_used" {
                    break event;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(event, json!({"event": "artifact_offline_export_used", "app": "tui"}));
    }
}

#[tokio::test]
async fn offline_library_uses_the_accepted_new_title_for_unchanged_html() {
    for from_library in [true, false] {
        let mut f = Fixture::start().await;
        f.export(KeyCode::Char('f')).await;
        let renamed = {
            let mut host = f.host.locked();
            host.title = "Renamed report";
            host.rev = 41;
            host.artifact()
        };
        if from_library {
            f.app.on_key(KeyEvent::from(KeyCode::Esc));
            f.app.open_library();
            f.until(|app| {
                let Some(Overlay::Library(library)) = app.overlays.last() else { return false };
                library
                    .items
                    .iter()
                    .flatten()
                    .any(|item| matches!(item, LibraryItem::Artifact(artifact) if artifact.title == "Renamed report"))
            })
            .await;
        } else {
            f.app.on_msg(Msg::Event(json!({"type": "artifact", "artifact": renamed, "rev": 41})));
        }
        f.disconnect();
        f.app.on_key(KeyEvent::from(KeyCode::Esc));
        f.app.open_library();
        f.export(KeyCode::Char('f')).await;
        f.export(KeyCode::Enter).await;
        assert_eq!(f.bytes("Renamed report.html"), b"<p>Original</p>");
        assert_eq!(f.bytes("browser/Renamed report.html"), b"<p>Original</p>");
        assert_eq!(f.host.locked().reads, 1);
    }
}

#[tokio::test]
async fn offline_library_withholds_cached_html_when_the_digest_changes() {
    let mut f = Fixture::start().await;
    f.export(KeyCode::Char('f')).await;
    let updated = {
        let mut host = f.host.locked();
        host.report = b"<p>Modified</p>".to_vec();
        host.rev = 41;
        host.artifact()
    };
    f.app.on_msg(Msg::Event(json!({"type": "artifact", "artifact": updated, "rev": 41})));
    f.disconnect();
    f.expect_withheld();
    assert_eq!(f.host.locked().reads, 1);
}

#[tokio::test]
async fn offline_export_withholds_previous_versions_and_online_export_refreshes() {
    let mut f = Fixture::start().await;
    f.export(KeyCode::Char('f')).await;
    f.disconnect();
    f.connect("host", "computer");
    f.disconnect();
    f.expect_withheld();

    f.connect("host", "computer");
    let restored = {
        let mut host = f.host.locked();
        host.rev = 12;
        host.report = b"<p>Restored</p>".to_vec();
        host.artifact()
    };
    f.app.on_msg(Msg::Event(json!({"type": "artifact", "artifact": restored, "rev": 12})));
    f.disconnect();
    f.expect_withheld();
    f.connect("host", "computer");
    f.export(KeyCode::Char('f')).await;
    assert_eq!(f.bytes("Report (2).html"), b"<p>Restored</p>");
    assert_eq!(f.host.locked().reads, 2, "the online action reads the current version");

    f.disconnect();
    f.connect("host", "replacement-computer");
    f.disconnect();
    f.expect_withheld();
}

#[tokio::test]
async fn a_refused_online_artifact_read_never_falls_back_to_cached_html() {
    let mut f = Fixture::start().await;
    f.export(KeyCode::Char('f')).await;
    f.host.locked().denied = true;
    f.export(KeyCode::Char('f')).await;
    assert_eq!(f.app.hint.as_ref().map(|(hint, _)| hint.as_str()), Some("Download failed: invalid token"));
    assert!(!f.dir.join("Report (2).html").exists());
    f.disconnect();
    f.expect_withheld();
}

#[tokio::test]
async fn a_late_read_cannot_export_or_seed_the_cache_after_reconnect() {
    let mut f = Fixture::start().await;
    f.app.on_key(KeyEvent::from(KeyCode::Char('f')));
    let read = timeout(Duration::from_secs(5), async {
        loop {
            let msg = f.messages.recv().await.unwrap();
            if matches!(msg, Msg::ArtifactRead { .. }) {
                break msg;
            }
            f.app.on_msg(msg);
        }
    })
    .await
    .unwrap();
    f.disconnect();
    f.connect("host", "computer");
    f.app.on_msg(read);
    f.until(|app| app.download.is_none()).await;
    assert!(!f.dir.join("Report.html").exists());
    f.disconnect();
    f.expect_withheld();
}
