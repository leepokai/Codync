//! The real browser: downloads it, then drives a page of this test's own server. Off unless
//! `CODYNC_TEST_BROWSER` names a folder to keep the download in (230 MB): CI sets it on Linux and Windows.

#![expect(clippy::unwrap_used, reason = "a test's helpers fail the test")]

use codync_browser::chrome::Chrome;
use codync_browser::command::Session;
use codync_browser::downloads::State;
use codync_browser::install;
use codync_browser::view::{View, forget_passwords};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

const LIMIT: Duration = Duration::from_secs(60);
const PAGE: &str = "<title>Shop</title><h1>Sign in</h1><form action=/in><label>Name<input id=name name=n></label>\
                    <input type=file id=file><button>Go</button></form><a href=/who target=_blank>Who</a>\
                    <a id=get href=/file download=menu.txt>Get</a>";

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
                } else if request.starts_with("GET /asks") {
                    ("", "<script>document.title = 'Said ' + confirm('First?')</script>".to_owned())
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

    let chrome = Chrome::start(&browser.chrome, &profile, &root.join("down")).await.unwrap();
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

    let chrome = Chrome::start(&browser.chrome, &profile, &root.join("down")).await.unwrap();
    let address = chrome.board().address(uploads.clone()).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    all_ok(&run(&session, &[&["open", &format!("{site}/who")], &["wait", "--text", "Signed in"]]).await);
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_page_opened_as_the_browser_starts_loads() {
    let Some(browser) = browser().await else { return };
    // Several, since a start that drops its pages doesn't drop every one.
    for _ in 0..5 {
        let (Place { root, .. }, site) = (place(), site().await);
        let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
        let board = chrome.board();
        let tab = board.call(None, "Target.createTarget", json!({"url": "about:blank"})).await.unwrap();
        let attach = json!({"targetId": tab["targetId"], "flatten": true});
        let session = board.call(None, "Target.attachToTarget", attach).await.unwrap();
        let opened = board.call(session["sessionId"].as_str(), "Page.navigate", json!({"url": site})).await.unwrap();
        assert_eq!(opened["errorText"], Value::Null, "{opened:#?}");
        chrome.close().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn files_outside_the_browsers_folders_stay_out_of_reach() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let secret = root.join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();

    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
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
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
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
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let mut open = Vec::new();
    for name in ["a", "b"] {
        let address = chrome.board().address(uploads.clone()).unwrap();
        let session = Session::open(&browser.agent_browser, &root.join("s"), name, &address).await.unwrap();
        all_ok(&run(&session, &[&["open", &format!("{site}/?{name}")]]).await);
        open.push((session, address));
    }
    // A link that opens a tab: it belongs to the conversation that followed it.
    all_ok(&run(&open[0].0, &[&["click", "a[target]"]]).await);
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

#[tokio::test]
async fn a_conversation_still_open_ends_with_its_address() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let mut open = Vec::new();
    for name in ["a", "b"] {
        let address = chrome.board().address(uploads.clone()).unwrap();
        let session = Session::open(&browser.agent_browser, &root.join("s"), name, &address).await.unwrap();
        all_ok(&run(&session, &[&["open", &format!("{site}/?{name}")]]).await);
        open.push((session, address));
    }
    chrome.board().retire(&open[0].1).await;
    let after = run(&open[0].0, &[&["open", &format!("{site}/?after")]]).await;
    assert_eq!(after[0]["ok"], false, "{after:#?}");
    all_ok(&run(&open[1].0, &[&["get", "value", "#name"]]).await);
    // Chrome answers before a tab is gone.
    let closed = async {
        loop {
            let tabs = chrome.board().call(None, "Target.getTargets", json!({})).await.unwrap().to_string();
            assert!(tabs.contains("/?b") && !tabs.contains("/?after"), "{tabs}");
            if !tabs.contains("/?a") {
                break;
            }
        }
    };
    tokio::time::timeout(LIMIT, closed).await.expect("its tab closes with its address");
    for (session, _) in &open {
        session.close().await;
    }
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn what_the_user_answers_a_page_stays_with_them() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let board = chrome.board();
    let mut client = tokio_tungstenite::connect_async(board.address(uploads).unwrap()).await.unwrap().0;
    let mut heard = Vec::new();
    let mut ask = async |session: Option<&str>, method: &str, params: Value| {
        let mut asked = json!({"id": 1, "method": method, "params": params});
        if let Some(session) = session {
            asked["sessionId"] = session.into();
        }
        client.send(Message::text(asked.to_string())).await.unwrap();
        loop {
            let message = tokio::time::timeout(LIMIT, client.next()).await.unwrap().unwrap().unwrap();
            let message: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
            if message["id"] == 1 {
                return (message["result"].clone(), std::mem::take(&mut heard));
            }
            heard.push(message);
        }
    };
    let tab = ask(None, "Target.createTarget", json!({"url": site})).await.0;
    let attach = json!({"targetId": tab["targetId"], "flatten": true});
    let theirs = ask(None, "Target.attachToTarget", attach.clone()).await.0["sessionId"].as_str().unwrap().to_owned();
    ask(Some(&theirs), "Page.enable", json!({})).await;
    // The tab is blank until the site answers, and what is set up there goes with it.
    let title = json!({"expression": "document.readyState + document.title"});
    let loaded = async {
        while ask(Some(&theirs), "Runtime.evaluate", title.clone()).await.0["result"]["value"] != "completeShop" {}
    };
    tokio::time::timeout(LIMIT, loaded).await.expect("the page loads");
    // The user's side, which the host has on a session of its own.
    let users =
        board.call(None, "Target.attachToTarget", attach).await.unwrap()["sessionId"].as_str().unwrap().to_owned();
    board.call(Some(&users), "Page.enable", json!({})).await.unwrap();

    let prompt = "setTimeout(() => { window.said = prompt('Code sent to 555', 'draft') }, 300)";
    ask(Some(&theirs), "Runtime.evaluate", json!({"expression": prompt})).await;
    board.hold(true);
    let answer = json!({"accept": true, "promptText": "hunter2"});
    let answered =
        async { while board.call(Some(&users), "Page.handleJavaScriptDialog", answer.clone()).await.is_err() {} };
    tokio::time::timeout(LIMIT, answered).await.expect("the page asks");
    // Chrome answers the user's side before it tells the others that the dialog closed.
    let is_dialog = |event: &Value| event["method"].as_str().unwrap().contains("Dialog");
    let mut events = Vec::new();
    let told = async {
        while events.iter().filter(|e| is_dialog(e)).count() < 2 {
            events.extend(ask(None, "Browser.getVersion", json!({})).await.1);
        }
    };
    tokio::time::timeout(LIMIT, told).await.expect("the bot's side hears of the dialog's start and end");
    let dialogs: Vec<_> = events.iter().filter(|e| is_dialog(e)).collect();
    assert_eq!(dialogs.len(), 2, "{events:#?}");
    assert_eq!(dialogs[1]["params"]["result"], true, "{events:#?}");
    let told = json!(events).to_string();
    assert!(!["555", "draft", "hunter2"].iter().any(|words| told.contains(words)), "{told}");
    board.hold(false);
    let said = ask(Some(&theirs), "Runtime.evaluate", json!({"expression": "window.said"})).await.0;
    assert_eq!(said["result"]["value"], "hunter2", "the page has the answer");
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_file_a_page_hands_out_is_kept_for_the_bot() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let address = chrome.board().address(uploads.clone()).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    all_ok(&run(&session, &[&["open", &site], &["click", "#get"]]).await);
    let started = async {
        while chrome.downloads().all().is_empty() {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(LIMIT, started).await.expect("a download");
    let download = chrome.downloads().ended(0, LIMIT).await.unwrap();
    assert_eq!((download.name.as_str(), download.state), ("menu.txt", State::Done));
    assert_eq!(std::fs::read_to_string(chrome.downloads().file(&download)).unwrap(), PAGE);
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// The next picture of `view` that isn't `before`.
async fn picture(view: &Arc<View>, before: &str) -> String {
    let another = async {
        let mut seen = 0;
        loop {
            let shown = view.next(seen).await;
            match shown.picture {
                Some(picture) if picture.jpeg != before => return picture.jpeg.clone(),
                _ => seen = shown.number,
            }
        }
    };
    tokio::time::timeout(LIMIT, another).await.expect("another picture")
}

#[tokio::test]
async fn the_user_answers_what_a_page_asked_before_they_looked_and_sees_a_crashed_page_again() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let board = chrome.board();
    let address = board.address(uploads).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    let ask = "setTimeout(() => { document.title = 'Said ' + confirm('Sure?') }); 1";
    all_ok(&run(&session, &[&["open", &site], &["eval", ask]]).await);
    board.hold(true);
    let view = View::new(board.clone(), address.clone());
    let act = async |input: Value| view.act(serde_json::from_value(input).unwrap()).await;
    let asked = async { while view.next(0).await.dialog.is_none_or(|dialog| dialog.text != "Sure?") {} };
    tokio::time::timeout(LIMIT, asked).await.expect("the question");
    act(json!({"type": "dialog", "accept": true})).await.unwrap();
    picture(&view, "").await;
    board.hold(false);
    assert_eq!(run(&session, &[&["eval", "document.title"]]).await[0]["result"]["result"], "Said true");

    // Ended as the system ends one that takes too much memory. `Page.crash` leaves the process hanging on Linux.
    let running = board.call(None, "SystemInfo.getProcessInfo", json!({})).await.unwrap();
    for page in running["processInfo"].as_array().unwrap().iter().filter(|p| p["type"] == "renderer") {
        let pid = page["id"].to_string();
        let (program, args) =
            if cfg!(windows) { ("taskkill", vec!["/F", "/PID", &pid]) } else { ("kill", vec!["-KILL", &pid]) };
        assert!(std::process::Command::new(program).args(args).status().unwrap().success());
    }
    let gone = async {
        while view.next(0).await.picture.is_some() {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(LIMIT, gone).await.expect("no picture of a page that is gone");
    board.hold(true);
    act(json!({"type": "reload"})).await.unwrap();
    picture(&view, "").await;
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn the_user_answers_what_a_new_tab_asks_as_it_opens() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let board = chrome.board();
    let address = board.address(uploads).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    let ready =
        "Object.assign(document.querySelector('a[target]'), {href: '/asks', style: 'position:fixed;inset:0'}); 1";
    all_ok(&run(&session, &[&["open", &site], &["eval", ready]]).await);
    board.hold(true);
    let view = View::new(board.clone(), address.clone());
    let act = async |input: Value| view.act(serde_json::from_value(input).unwrap()).await;
    picture(&view, "").await;
    for phase in ["down", "up"] {
        act(json!({"type": "pointer", "phase": phase, "x": 0.5, "y": 0.5})).await.unwrap();
    }
    let asked = async { while view.next(0).await.dialog.is_none_or(|dialog| dialog.text != "First?") {} };
    tokio::time::timeout(LIMIT, asked).await.expect("the question");
    act(json!({"type": "dialog", "accept": true})).await.unwrap();
    picture(&view, "").await;
    let on = board.front(&address).unwrap();
    assert!(on.1.ends_with("/asks"), "{on:?}");
    let tabs = board.call(None, "Target.getTargets", json!({})).await.unwrap();
    let tab = tabs["targetInfos"].as_array().unwrap().iter().find(|tab| tab["targetId"] == on.0.as_str()).unwrap();
    assert_eq!(tab["title"], "Said true");
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_tab_that_closes_gives_way_to_the_one_the_user_was_on() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let board = chrome.board();
    let address = board.address(uploads).unwrap();
    let session = Session::open(&browser.agent_browser, &root.join("s"), "a", &address).await.unwrap();
    all_ok(&run(&session, &[&["open", &site]]).await);
    for n in 1..6 {
        all_ok(&run(&session, &[&["tab", "new", &format!("{site}/?{n}")]]).await);
    }
    let wide = "document.querySelector('a[target]').style = 'position:fixed;inset:0'; 1";
    all_ok(&run(&session, &[&["tab", "t3"], &["eval", wide]]).await);
    let was = board.front(&address).unwrap();
    assert!(was.1.ends_with("/?2"), "{was:?}");
    board.hold(true);
    let view = View::new(board.clone(), address.clone());
    picture(&view, "").await;
    for phase in ["down", "up"] {
        let press = json!({"type": "pointer", "phase": phase, "x": 0.5, "y": 0.5});
        view.act(serde_json::from_value(press).unwrap()).await.unwrap();
    }
    let front = async |is: bool| {
        while (board.front(&address).unwrap().0 == was.0) != is {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(LIMIT, front(false)).await.expect("the new tab in front");
    view.act(serde_json::from_value(json!({"type": "back"})).unwrap()).await.unwrap();
    tokio::time::timeout(LIMIT, async {
        while board.tabs(&address) > 6 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the new tab closed");
    assert_eq!(board.front(&address), Some(was));
    session.close().await;
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}

/// Two tab sets are watched at once; the user signs in on one, and what they typed and didn't send is gone after.
#[tokio::test]
async fn the_user_sees_a_conversations_tab_and_works_in_it() {
    let Some(browser) = browser().await else { return };
    let (Place { root, uploads }, site) = (place(), site().await);
    let chrome = Chrome::start(&browser.chrome, &root.join("profile"), &root.join("down")).await.unwrap();
    let board = chrome.board();
    let mut open = Vec::new();
    for name in ["a", "b"] {
        let address = board.address(uploads.clone()).unwrap();
        let session = Session::open(&browser.agent_browser, &root.join("s"), name, &address).await.unwrap();
        all_ok(&run(&session, &[&["open", &format!("{site}/?{name}")]]).await);
        open.push((session, View::new(board.clone(), address.clone()), address));
    }
    for (_, view, address) in &open {
        let shown = view.next(0).await;
        assert!(shown.picture.is_some_and(|p| p.jpeg.starts_with("/9j/") && p.width > 1000.0), "a JPEG");
        assert!(board.front(address).unwrap().1.starts_with(&site));
    }
    let (session, view, address) = &open[0];
    let act = async |input: Value| view.act(serde_json::from_value(input).unwrap()).await.unwrap();
    let read = async |script: &str| {
        board.hold(false);
        let read = run(session, &[&["eval", script]]).await[0]["result"]["result"].clone();
        board.hold(true);
        read
    };
    let page = "document.body.innerHTML = '<input type=password autofocus style=\"position:fixed;inset:0\">'; \
                document.querySelector('input').onkeydown = e => { if (e.key == 'F') confirm('Sure?') }; 1";
    read(page).await;
    // Another conversation's picture moves on meanwhile.
    let other = picture(&open[1].1, "").await;
    let seen = picture(view, "").await;
    for phase in ["down", "up"] {
        act(json!({"type": "pointer", "phase": phase, "x": 0.5, "y": 0.5})).await;
    }
    for text in ["hunter", "2"] {
        act(json!({"type": "text", "text": text})).await;
    }
    act(json!({"type": "key", "key": "ArrowLeft"})).await;
    act(json!({"type": "key", "key": "Backspace"})).await;
    picture(view, &seen).await;
    assert_eq!(read("document.querySelector('input').value").await, "hunte2");
    let paint = "document.body.style.background = 'red'; 1";
    board.hold(false);
    all_ok(&run(&open[1].0, &[&["eval", paint]]).await);
    board.hold(true);
    // A tab behind another is shown too.
    picture(&open[1].1, &other).await;

    act(json!({"type": "text", "text": "F"})).await;
    assert_eq!(view.next(0).await.dialog.unwrap().text, "Sure?");
    act(json!({"type": "dialog", "accept": true})).await;
    forget_passwords(board, std::slice::from_ref(view)).await.unwrap();
    assert_eq!(read("document.querySelector('input').value").await, "", "a password that wasn't sent is gone");

    act(json!({"type": "go", "url": format!("{site}/?again")})).await;
    let tab = board.front(address).unwrap().0;
    read("document.querySelector('a[target]').style = 'position:fixed;inset:0'; 1").await;
    for phase in ["down", "up"] {
        act(json!({"type": "pointer", "phase": phase, "x": 0.5, "y": 0.5})).await;
    }
    let front = async |is: bool| {
        let moved = async {
            while (board.front(address).unwrap().0 == tab) != is {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(LIMIT, moved).await.expect("the other tab in front");
    };
    front(false).await;
    act(json!({"type": "back"})).await;
    front(true).await;
    for (session, _, _) in &open {
        session.close().await;
    }
    chrome.close().await;
    std::fs::remove_dir_all(root).unwrap();
}
