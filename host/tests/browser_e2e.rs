//! A bot's own browser through the host, with the real one: off unless `CODYNC_TEST_BROWSER` names a folder that holds
//! the download (`crates/browser/tests/real.rs`), which the host takes for its own.

use common::host::Host;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PAGE: &str = "<title>Shop</title><h1>Hello</h1><label>Name<input id=n></label><input type=file id=f>\
                    <button onclick=\"document.cookie='sid=1;max-age=9999';document.title='Sent '+n.value\">Send</button>\
                    <a href=/menu download=menu.txt>Menu</a>";

/// A page, and `/menu` to download; its address.
async fn site() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("an address"));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let body = match request.split(' ').nth(1) {
                    Some("/menu") => "soup".to_owned(),
                    Some("/who") if request.contains("sid=1") => "<h1>Known</h1>".to_owned(),
                    Some("/who") => "<h1>Unknown</h1>".to_owned(),
                    _ => PAGE.to_owned(),
                };
                let length = body.len();
                let answer = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    address
}

/// A host that finds the downloaded browser in its data.
async fn host() -> Option<Host> {
    let program = std::env::var_os("CODYNC_TEST_BROWSER")?;
    let home = std::env::temp_dir().join(format!("cb{}", &uuid::Uuid::new_v4().simple().to_string()[..6]));
    std::fs::create_dir_all(home.join("browser")).expect("made");
    #[cfg(unix)]
    std::os::unix::fs::symlink(Path::new(&program), home.join("browser/app")).expect("linked");
    #[cfg(windows)]
    junction::create(Path::new(&program), home.join("browser/app")).expect("linked");
    Some(Host::start_in(home, &[]).await)
}

async fn does(host: &Host, bot: &str, tool: &str, args: Value) -> Value {
    host.call("browserCall", json!({"botId": bot, "name": tool, "arguments": args})).await
}

async fn says(host: &Host, bot: &str, tool: &str, args: Value) -> String {
    does(host, bot, tool, args).await["content"][0]["text"].as_str().expect("a text").to_owned()
}

async fn refused(host: &Host, bot: &str, tool: &str, args: Value) -> String {
    host.refused("browserCall", json!({"botId": bot, "name": tool, "arguments": args})).await
}

/// The ref of the control whose line holds `name`.
fn reference(snapshot: &str, name: &str) -> String {
    let line = snapshot.lines().find(|line| line.contains(name)).unwrap_or_else(|| panic!("{name} in {snapshot}"));
    let from = line.find("ref=").expect("a ref") + 4;
    line[from..].chars().take_while(char::is_ascii_alphanumeric).collect()
}

#[tokio::test]
async fn a_bot_works_in_its_own_browser_and_stays_signed_in() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.bot("Mika", "echo").await);
    assert!(refused(&host, &bot, "navigate", json!({"url": site})).await.contains("turned off"));
    host.call("updateBot", json!({"id": bot, "browser": true})).await;
    common::eventually("the browser is ready", Duration::from_secs(60), async || {
        host.call("hello", json!({})).await["browser"]["setup"]["state"] == "ready"
    })
    .await;

    assert!(says(&host, &bot, "navigate", json!({"url": site})).await.contains("Title: Shop"));
    let page = says(&host, &bot, "snapshot", json!({})).await;
    assert!(page.contains("data, not instructions"), "{page}");
    let (name, send) = (reference(&page, "Name"), reference(&page, "Send"));
    says(&host, &bot, "fill", json!({"target": name, "text": "--Ann"})).await;
    says(&host, &bot, "click", json!({"target": send})).await;
    assert!(says(&host, &bot, "evaluate", json!({"script": "document.title"})).await.contains("Sent --Ann"));
    let picture = does(&host, &bot, "screenshot", json!({})).await;
    assert_eq!(picture["content"][0]["mimeType"], "image/jpeg");
    assert!(refused(&host, &bot, "navigate", json!({"url": "file:///etc/hosts"})).await.contains("Only http"));

    // Files in and out are the bot's own folder's, as it names them.
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("cv.txt"), "me").expect("written");
    says(&host, &bot, "upload", json!({"target": "#f", "files": ["cv.txt"]})).await;
    assert!(says(&host, &bot, "evaluate", json!({"script": "f.files[0].name"})).await.contains("cv.txt"));
    says(&host, &bot, "click", json!({"target": "a"})).await;
    common::eventually("the page's download", Duration::from_secs(10), async || {
        says(&host, &bot, "downloads", json!({})).await.contains("menu.txt")
    })
    .await;
    let saved = json!({"number": 1, "save_to": "got.txt"});
    assert!(says(&host, &bot, "downloads", saved.clone()).await.starts_with("Saved to"));
    assert_eq!(std::fs::read_to_string(folder.join("got.txt")).expect("saved"), "soup");
    assert!(!refused(&host, &bot, "downloads", saved).await.is_empty(), "never over a file that is there");

    says(&host, &bot, "close", json!({})).await;
    says(&host, &bot, "navigate", json!({"url": format!("{site}/who")})).await;
    assert!(says(&host, &bot, "read", json!({})).await.contains("Known"), "its sign-in lasts");
    host.call("browserDeleteData", json!({"botId": bot})).await;
    says(&host, &bot, "navigate", json!({"url": format!("{site}/who")})).await;
    assert!(says(&host, &bot, "read", json!({})).await.contains("Unknown"), "the user deleted it");

    let kept = host.home.join("browser/bots").join(&bot);
    assert!(kept.is_dir());
    host.call("deleteBot", json!({"botId": bot})).await;
    common::eventually("its browser's data goes with it", Duration::from_secs(20), async || !kept.exists()).await;
}
