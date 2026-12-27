//! The real browser: downloads it, then drives a page of this test's own server. Off unless
//! `CODYNC_TEST_BROWSER` names a folder to keep the download in (230 MB): CI sets it on Linux and Windows.

#![expect(clippy::unwrap_used, reason = "a test's helpers fail the test")]

use codync_browser::chrome::Chrome;
use codync_browser::command::Session;
use codync_browser::install;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LIMIT: Duration = Duration::from_secs(60);
const PAGE: &str = "<title>Shop</title><h1>Sign in</h1><form action=/in><label>Name<input id=name name=n></label>\
                    <input type=file id=file><button>Go</button></form><a href=/who target=_blank>Who</a>";

/// Serves a sign-in page, `/in` which sets a cookie that ends with the browser; its address.
async fn site() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let (head, body) = if request.starts_with("GET /in") {
                    ("set-cookie: sid=42\r\n", "<h1>Welcome</h1>".to_owned())
                } else if request.starts_with("GET /who") {
                    ("", format!("<h1>{}</h1>", if request.contains("sid=42") { "Signed in" } else { "Nobody" }))
                } else {
                    ("", PAGE.to_owned())
                };
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\n{head}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    address
}

async fn run(session: &Session, commands: &[&[&str]]) -> Vec<Value> {
    let commands: Vec<Vec<String>> = commands.iter().map(|c| c.iter().map(|a| (*a).to_owned()).collect()).collect();
    let outcomes = session.run(&commands, LIMIT).await.unwrap();
    outcomes.into_iter().map(|o| json!({"ok": o.success, "result": o.result, "error": o.error})).collect()
}

fn all_ok(outcomes: &[Value]) {
    assert!(outcomes.iter().all(|o| o["ok"] == true), "{outcomes:#?}");
}

struct Place {
    root: PathBuf,
    uploads: PathBuf,
}

fn place() -> Place {
    let root = std::env::temp_dir().join(format!("cb-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    let uploads = root.join("up");
    std::fs::create_dir_all(&uploads).unwrap();
    std::fs::write(uploads.join("cv.txt"), "x").unwrap();
    Place { root, uploads }
}

async fn browser() -> Option<install::Installed> {
    let root = std::env::var_os("CODYNC_TEST_BROWSER")?;
    Some(install::install(Path::new(&root), &reqwest::Client::new(), |_| ()).await.unwrap())
}

#[tokio::test]
async fn a_bot_signs_in_and_stays_signed_in_after_the_browser_closes() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let profile = root.join("profile");

    let chrome = Chrome::start(&browser.chrome, &profile).await.unwrap();
    let address = chrome.board().address(uploads.clone()).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    let typed = "--json \"a b\"";
    let outcomes = run(
        &session,
        &[
            &["open", &site],
            &["fill", "#name", "--", typed],
            &["get", "value", "#name"],
            &["snapshot", "-i"],
            &["click", "button"],
            &["wait", "--text", "Welcome"],
        ],
    )
    .await;
    all_ok(&outcomes);
    assert_eq!(outcomes[2]["result"]["value"], typed, "{outcomes:#?}");
    session.close().await;
    chrome.close().await;

    let chrome = Chrome::start(&browser.chrome, &profile).await.unwrap();
    let address = chrome.board().address(uploads.clone()).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    all_ok(&run(&session, &[&["open", &format!("{site}/who")], &["wait", "--text", "Signed in"]]).await);
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn files_outside_the_browsers_folders_stay_out_of_reach() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let secret = root.join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();

    let chrome = Chrome::start(&browser.chrome, &root.join("profile")).await.unwrap();
    let address = chrome.board().address(uploads.clone()).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    let file = format!("file://{}", secret.display());
    assert_eq!(run(&session, &[&["open", &file]]).await[0]["ok"], false);
    all_ok(&run(&session, &[&["open", "about:blank"], &["eval", &format!("location.href = {file:?}; 1")]]).await);
    let shown = run(&session, &[&["get", "url"]]).await;
    assert!(!shown[0]["result"].to_string().contains("file:"), "{shown:#?}");

    all_ok(&run(&session, &[&["open", &site]]).await);
    let staged = uploads.join("cv.txt");
    all_ok(&run(&session, &[&["upload", "#file", staged.to_str().unwrap()]]).await);
    assert_eq!(run(&session, &[&["upload", "#file", secret.to_str().unwrap()]]).await[0]["ok"], false);
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_conversation_waits_while_the_user_has_the_browser() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile")).await.unwrap();
    let address = chrome.board().address(uploads.clone()).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    all_ok(&run(&session, &[&["open", &site]]).await);
    chrome.board().hold(true);
    let held = run(&session, &[&["get", "value", "#name"]]).await;
    assert!(held[0]["error"].as_str().unwrap().contains("in control"), "{held:#?}");
    chrome.board().hold(false);
    all_ok(&run(&session, &[&["get", "value", "#name"]]).await);
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn two_conversations_keep_to_their_own_tabs() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile")).await.unwrap();
    let mut open = Vec::new();
    for name in ["a", "b"] {
        let address = chrome.board().address(uploads.clone()).unwrap();
        let session = Session::open(&browser.agent_browser, &root.join("s"), name, &address).await.unwrap();
        all_ok(&run(&session, &[&["open", &format!("{site}/?{name}")]]).await);
        open.push((session, address));
    }
    // A link that opens a tab: it belongs to the conversation that followed it.
    all_ok(&run(&open[0].0, &[&["click", "a"]]).await);
    for ((session, _), theirs) in open.iter().zip([vec!["/?a", "/who"], vec!["/?b"]]) {
        let theirs: Vec<_> = theirs.iter().map(|path| format!("{site}{path}")).collect();
        let seen = async {
            loop {
                let tabs = run(session, &[&["tab"]]).await;
                let tabs = tabs[0]["result"]["tabs"].as_array().unwrap().iter();
                let mut urls: Vec<_> = tabs.map(|t| t["url"].as_str().unwrap().to_owned()).collect();
                urls.retain(|url| url != "about:blank");
                urls.sort();
                if urls == theirs {
                    break;
                }
            }
        };
        tokio::time::timeout(LIMIT, seen).await.expect("its own tabs, no others");
    }
    for (session, address) in &open {
        session.close().await;
        chrome.board().retire(address).await;
    }
    // Chrome answers before a tab is gone.
    let closed = async {
        while chrome.board().call(None, "Target.getTargets", json!({})).await.unwrap().to_string().contains(&site) {}
    };
    tokio::time::timeout(LIMIT, closed).await.expect("its tabs close with a conversation");
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}
