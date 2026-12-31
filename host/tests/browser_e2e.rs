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

const LOGIN: &str = "<title>Sign in</title><form method=post action=/in><input type=password name=pw></form>";
const PASSWORD: &str = "correct-horse-9";
/// A sign-in made of web components. Its title gets a `+` for each field that is filled.
const SHADOW: &str = "<title>Shadow</title><div id=host></div><script>host.attachShadow({mode: 'open'}).innerHTML = \
                      '<div></div><input type=password>'; host.shadowRoot.querySelector('div').attachShadow({mode: 'open'})\
                      .innerHTML = '<input type=password>'; host.addEventListener('input', event => { \
                      if (event.composedPath()[0].value) document.title += '+' })</script>";
/// Shows what is typed in plain letters, as the eye beside a password does.
const PLAIN: &str = "<title>Plain</title><input type=text name=userPassword>";
/// Enter has it ask something, which holds the page.
const ALERT: &str = "<title>Alert</title><input type=password \
                     onkeydown=\"if (event.key == 'Enter') setTimeout(() => alert('Wrong password'))\">";
/// Enter has it wait for an answer of the port after its `#`, which holds the page.
const STUCK: &str = "<title>Stuck</title><input type=password onkeydown=\"if (event.key == 'Enter') setTimeout(() => { \
                     const ask = new XMLHttpRequest(); ask.open('GET', 'http://127.0.0.1:' + location.hash.slice(1), \
                     false); ask.send(); }, 200)\">";

/// A page, `/menu` to download, and `/login`, which knows whoever sends [`PASSWORD`]; its address.
async fn site() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("an address"));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = vec![0; 8192];
                let mut read = stream.read(&mut request).await.unwrap_or(0);
                // What a form sends may come after its headers.
                while request.starts_with(b"POST") && !request[..read].windows(3).any(|w| w == b"pw=") {
                    match stream.read(&mut request[read..]).await {
                        Ok(more) if more > 0 => read += more,
                        _ => break,
                    }
                }
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let body = match request.split(' ').nth(1) {
                    Some("/menu") => "soup".to_owned(),
                    Some("/who") if request.contains("sid=1") => "<h1>Known</h1>".to_owned(),
                    Some("/login") => LOGIN.to_owned(),
                    Some("/shadow") => SHADOW.to_owned(),
                    Some("/plain") => PLAIN.to_owned(),
                    Some("/alert") => ALERT.to_owned(),
                    Some("/stuck") => STUCK.to_owned(),
                    Some("/in") if request.contains(&format!("pw={PASSWORD}")) => {
                        "<title>In</title><script>document.cookie='sid=1;max-age=9999'</script>".to_owned()
                    }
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
    browser_host(None).await
}

async fn browser_host(project: Option<&Path>) -> Option<Host> {
    let program = std::env::var_os("CODYNC_TEST_BROWSER")?;
    let home = std::env::temp_dir().join(format!("cb{}", &uuid::Uuid::new_v4().simple().to_string()[..6]));
    std::fs::create_dir_all(home.join("browser")).expect("made");
    #[cfg(unix)]
    std::os::unix::fs::symlink(Path::new(&program), home.join("browser/app")).expect("linked");
    #[cfg(windows)]
    junction::create(Path::new(&program), home.join("browser/app")).expect("linked");
    // Keep the Chrome socket path short but put sandboxed workspaces outside temporary folders.
    #[cfg(not(unix))]
    let _ = project;
    #[cfg(unix)]
    if let Some(project) = project {
        std::fs::create_dir_all(project).expect("test folder");
        std::os::unix::fs::symlink(project, home.join("bots")).expect("linked bot workspaces");
        return Some(Host::start_in(home, &[("CODYNC_SANDBOX", std::ffi::OsStr::new("on"))]).await);
    }
    Some(Host::start_in(home, &[]).await)
}

/// Lets `bot` have a browser, and waits until it can.
async fn turn_on(host: &Host, bot: &str) {
    host.call("updateBot", json!({"id": bot, "browser": true})).await;
    common::eventually("the browser is ready", Duration::from_secs(60), async || {
        host.call("hello", json!({})).await["browser"]["setup"]["state"] == "ready"
    })
    .await;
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
    turn_on(&host, &bot).await;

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

async fn acts(host: &Host, bot: &str, inputs: Value) {
    host.call("browserInput", json!({"botId": bot, "inputs": inputs})).await;
}

/// What apps show of `bot`'s open browser; null when it is closed.
async fn shown(host: &Host, bot: &str) -> Value {
    let hello = host.call("hello", json!({})).await;
    let open = hello["browser"]["open"].as_array().expect("a list").iter().find(|open| open["botId"] == bot).cloned();
    let mut snapshot = open.unwrap_or_default();
    if let Some(row) = snapshot.as_object_mut() {
        assert!(row.remove("instance").expect("session instance").is_string());
        assert_eq!(row.remove("ownerId").expect("owning bot"), bot);
    }
    snapshot
}

#[tokio::test]
async fn a_bot_asks_the_user_to_sign_in_and_goes_on_when_they_hand_the_browser_back() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.fixture_bot("Mika", "team_agent.py", "").await);
    let asks = json!({"reason": "Sign in to the shop.", "done": "Done", "cannot": "Not now"});
    let rules = json!([
        {"when": "buy", "calls": [["browser", "navigate", {"url": site}], ["browser", "ask_user", asks]], "say": "Asked."},
        {"when": "Done", "calls": [["browser", "evaluate", {"script": "document.title + n.value"}]], "say": "Bought."},
    ]);
    std::fs::write(host.workspace(&bot).join("script.json"), rules.to_string()).expect("written");
    turn_on(&host, &bot).await;
    assert_eq!(host.call("browserFrame", json!({"botId": bot})).await, json!({"open": false}));
    // Muting the push still leaves a live request that can be answered by handing back.
    host.call("browserPreferences", json!({"botId": bot, "reminders": false})).await;
    let hello = host.call("hello", json!({})).await;
    assert_eq!(hello["browser"]["preferences"]["mutedBots"], json!([bot]));
    host.call("send", json!({"botId": bot, "text": "buy soup"})).await;
    host.reply(&bot, "Asked.").await;
    assert_eq!(shown(&host, &bot).await, json!({"botId": bot, "site": "127.0.0.1", "control": "bot", "asks": true}));

    let details = host.call("browserSession", json!({"botId": bot})).await;
    assert_eq!(details["ownerId"], bot);
    assert_eq!(details["control"], "bot");
    assert_eq!(details["asks"], true);
    assert!(details["inactiveSeconds"].is_u64());
    assert!(details["instance"].is_string());
    assert_eq!(details["tabs"][0]["site"], "127.0.0.1");
    assert!(!details.to_string().contains(&site));
    tokio::time::sleep(Duration::from_secs(1)).await;
    let later = host.call("browserSession", json!({"botId": bot})).await;
    assert_eq!(later["instance"], details["instance"]);
    assert!(later["inactiveSeconds"].as_u64().unwrap() > details["inactiveSeconds"].as_u64().unwrap());
    let frame = host.call("browserFrame", json!({"botId": bot})).await;
    assert!(frame["picture"]["jpeg"].as_str().expect("a picture").starts_with("/9j/"), "{frame}");
    assert_eq!((&frame["control"], &frame["url"]), (&json!("bot"), &json!(format!("{site}/"))));
    let key = json!([{"type": "key", "key": "Tab"}]);
    let early = host.refused("browserInput", json!({"botId": bot, "inputs": key})).await;
    assert!(early.contains("Take over first"), "{early}");
    let odd = host.refused("browserInput", json!({"botId": bot, "inputs": [{"type": "text", "txt": "hunter2"}]})).await;
    assert!(!odd.contains("hunter2"), "{odd}");

    host.call("browserControl", json!({"botId": bot, "take": true})).await;
    assert_eq!(shown(&host, &bot).await["control"], "user");
    acts(&host, &bot, json!([{"type": "key", "key": "Tab"}, {"type": "text", "text": "Ann"}])).await;
    // What the bot does meanwhile waits for the user.
    let mut reading = Box::pin(says(&host, &bot, "evaluate", json!({"script": "n.value"})));
    assert!(tokio::time::timeout(Duration::from_millis(300), &mut reading).await.is_err());
    acts(&host, &bot, json!([{"type": "text", "text": "a"}])).await;
    let handed = host.call("browserControl", json!({"botId": bot, "take": false}));
    assert!(tokio::join!(reading, handed).0.contains("Anna"));
    host.reply(&bot, "Bought.").await;
    assert_eq!(shown(&host, &bot).await, json!({"botId": bot, "site": "127.0.0.1", "control": "bot", "asks": false}));

    host.call("browserStop", json!({"botId": bot})).await;
    assert_eq!(shown(&host, &bot).await, Value::Null);
    // The user opens it themselves, and has it from the start.
    host.call("browserOpen", json!({"botId": bot})).await;
    acts(&host, &bot, json!([{"type": "go", "url": site}])).await;
    assert_eq!(shown(&host, &bot).await["control"], "user");
    host.call("browserControl", json!({"botId": bot, "take": false})).await;
    assert!(says(&host, &bot, "evaluate", json!({"script": "document.title"})).await.contains("Shop"));
}

#[tokio::test]
async fn a_card_the_user_answers_without_taking_over_no_longer_asks_for_them() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.fixture_bot("Mika", "team_agent.py", "").await);
    let asks = json!({"reason": "Sign in to the shop.", "done": "Done", "cannot": "Not now"});
    let rules = json!([
        {"when": "buy", "calls": [["browser", "navigate", {"url": site}], ["browser", "ask_user", asks]], "say": "Asked."},
        {"when": "Not now", "calls": [["browser", "navigate", {"url": format!("{site}/login")}]], "say": "Later."},
    ]);
    std::fs::write(host.workspace(&bot).join("script.json"), rules.to_string()).expect("written");
    turn_on(&host, &bot).await;
    host.call("send", json!({"botId": bot, "text": "buy soup"})).await;
    host.reply(&bot, "Asked.").await;
    assert_eq!(shown(&host, &bot).await["asks"], true);
    let history = host.call("history", json!({"botId": bot})).await;
    let mut cards = history["entries"].as_array().expect("entries").iter();
    let card = cards.rfind(|e| e["data"]["decision"] == true).expect("a card")["id"].clone();
    host.call("respondDecision", json!({"entryId": card, "option": "Not now"})).await;
    host.reply(&bot, "Later.").await;
    common::eventually("nothing asks for the user any more", Duration::from_secs(10), async || {
        shown(&host, &bot).await["asks"] == false
    })
    .await;
    // Nor does it take the browser from them later.
    host.call("browserControl", json!({"botId": bot, "take": true})).await;
    let reading = says(&host, &bot, "evaluate", json!({"script": "document.title"}));
    assert!(tokio::time::timeout(Duration::from_secs(3), reading).await.is_err(), "the bot waits for them");
    assert_eq!(shown(&host, &bot).await["control"], "user");
}

#[tokio::test]
async fn a_bot_asks_for_the_user_while_they_have_the_browser_and_hears_when_they_hand_it_back() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.fixture_bot("Mika", "team_agent.py", "").await);
    let asks = json!({"reason": "Tell me when you are signed in.", "done": "Done", "cannot": "Not now"});
    let rules = json!([
        {"when": "buy", "calls": [["browser", "ask_user", asks]], "say": "Asked."},
        {"when": "Done", "calls": [["browser", "evaluate", {"script": "document.title"}]], "say": "Bought."},
    ]);
    std::fs::write(host.workspace(&bot).join("script.json"), rules.to_string()).expect("written");
    turn_on(&host, &bot).await;
    host.call("browserOpen", json!({"botId": bot})).await;
    acts(&host, &bot, json!([{"type": "go", "url": site}])).await;
    host.call("send", json!({"botId": bot, "text": "buy soup"})).await;
    host.reply(&bot, "Asked.").await;
    assert_eq!(shown(&host, &bot).await, json!({"botId": bot, "site": "127.0.0.1", "control": "user", "asks": true}));
    host.call("browserControl", json!({"botId": bot, "take": false})).await;
    host.reply(&bot, "Bought.").await;
}

/// Has the user take over at `url` once the page is there: a key before that reaches none of its fields.
async fn takes_over_at(host: &Host, bot: &str, url: String) {
    says(host, bot, "navigate", json!({"url": url})).await;
    host.call("browserControl", json!({"botId": bot, "take": true})).await;
}

/// The files under `folder` that hold `text`.
fn holding(folder: &Path, text: &str) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).expect("listed").flatten() {
        // Not through the link to the download.
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            found.extend(holding(&entry.path(), text));
        } else if kind.is_file()
            && std::fs::read(entry.path()).is_ok_and(|b| b.windows(text.len()).any(|w| w == text.as_bytes()))
        {
            found.push(entry.path());
        }
    }
    found
}

#[tokio::test]
async fn a_password_the_user_types_signs_the_bot_in_and_is_kept_nowhere() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.fixture_bot("Mika", "team_agent.py", "").await);
    let asks = json!({"reason": "Sign in to the shop.", "done": "Done", "cannot": "Not now"});
    let rules = json!([
        {"when": "buy", "calls": [["browser", "navigate", {"url": format!("{site}/login")}], ["browser", "ask_user", asks]],
            "say": "Asked."},
        {"when": "Done", "calls": [["browser", "navigate", {"url": format!("{site}/who")}], ["browser", "read", {}]],
            "say": "Bought."},
    ]);
    std::fs::write(host.workspace(&bot).join("script.json"), rules.to_string()).expect("written");
    turn_on(&host, &bot).await;
    host.call("send", json!({"botId": bot, "text": "buy soup"})).await;
    host.reply(&bot, "Asked.").await;
    host.call("browserControl", json!({"botId": bot, "take": true})).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Tab"}, {"type": "text", "text": PASSWORD}])).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Enter"}])).await;
    common::eventually("the user is signed in", Duration::from_secs(10), async || {
        host.call("browserFrame", json!({"botId": bot})).await["url"] == format!("{site}/in")
    })
    .await;
    host.call("browserControl", json!({"botId": bot, "take": false})).await;
    host.reply(&bot, "Bought.").await;
    let calls = host.log(&bot, "calls.jsonl");
    assert!(calls.last().expect("its calls").to_string().contains("Known"), "{calls:?}");
    host.call("browserStop", json!({"botId": bot})).await;
    assert_eq!(holding(&host.home, PASSWORD), Vec::<std::path::PathBuf>::new());
}

#[tokio::test]
async fn what_the_user_was_still_typing_stops_when_the_bot_gets_the_browser_back() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.bot("Mika", "echo").await);
    turn_on(&host, &bot).await;
    takes_over_at(&host, &bot, format!("{site}/login")).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Tab"}])).await;
    let letters = json!({"botId": bot, "inputs": vec![json!({"type": "text", "text": "s"}); 300]});
    let back = async {
        tokio::time::sleep(Duration::from_millis(60)).await;
        host.call("browserControl", json!({"botId": bot, "take": false})).await;
    };
    let (stopped, ()) = tokio::join!(host.refused("browserInput", letters), back);
    assert!(stopped.contains("Take over first"), "{stopped}");
    let typed = json!({"script": "document.querySelector('input').value.length"});
    let typed = says(&host, &bot, "evaluate", typed).await;
    assert!(typed.contains("\n0\n"), "{typed}");
}

#[tokio::test]
async fn a_password_left_in_a_web_component_is_gone_when_the_bot_gets_the_browser_back() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.bot("Mika", "echo").await);
    turn_on(&host, &bot).await;
    takes_over_at(&host, &bot, format!("{site}/shadow")).await;
    let field = json!([{"type": "key", "key": "Tab"}, {"type": "text", "text": PASSWORD}]);
    acts(&host, &bot, field.clone()).await;
    acts(&host, &bot, field).await;
    host.call("browserControl", json!({"botId": bot, "take": false})).await;
    let left = "const root = host.shadowRoot; const inner = root.querySelector('div').shadowRoot; \
                document.title + [root, inner].map(r => r.querySelector('input').value.length)";
    let left = says(&host, &bot, "evaluate", json!({"script": left})).await;
    assert!(left.contains("Shadow++0,0"), "{left}");
}

#[tokio::test]
async fn a_password_left_in_plain_letters_is_gone_when_the_bot_gets_the_browser_back() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.bot("Mika", "echo").await);
    turn_on(&host, &bot).await;
    takes_over_at(&host, &bot, format!("{site}/plain")).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Tab"}, {"type": "text", "text": PASSWORD}])).await;
    host.call("browserControl", json!({"botId": bot, "take": false})).await;
    let left = json!({"script": "document.title + document.querySelector('input').value.length"});
    let left = says(&host, &bot, "evaluate", left).await;
    assert!(left.contains("Plain0"), "{left}");
}

#[tokio::test]
async fn a_bot_cant_go_back_to_a_page_the_user_left_a_password_on() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.bot("Mika", "echo").await);
    turn_on(&host, &bot).await;
    // Sent, then not sent, then not sent and shown in plain letters.
    for (page, sends) in [("login", true), ("login", false), ("plain", false)] {
        takes_over_at(&host, &bot, format!("{site}/{page}")).await;
        acts(&host, &bot, json!([{"type": "key", "key": "Tab"}, {"type": "text", "text": PASSWORD}])).await;
        let leave = if sends { json!({"type": "key", "key": "Enter"}) } else { json!({"type": "go", "url": site}) };
        acts(&host, &bot, json!([leave])).await;
        common::eventually("the user is elsewhere", Duration::from_secs(10), async || {
            let url = host.call("browserFrame", json!({"botId": bot})).await["url"].to_string();
            !url.contains(page) && url.contains(&site)
        })
        .await;
        host.call("browserControl", json!({"botId": bot, "take": false})).await;
        does(&host, &bot, "history", json!({"action": "back"})).await;
        let left = json!({"script": "location.pathname + ' ' + document.querySelector('input')?.value"});
        let left = says(&host, &bot, "evaluate", left).await;
        assert!(!left.contains(page) && !left.contains(PASSWORD), "{page}: {left}");
    }
}

#[tokio::test]
async fn a_password_left_on_a_page_that_asks_something_is_gone_when_the_bot_gets_the_browser_back() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.bot("Mika", "echo").await);
    turn_on(&host, &bot).await;
    takes_over_at(&host, &bot, format!("{site}/alert")).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Tab"}, {"type": "text", "text": PASSWORD}])).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Enter"}])).await;
    common::eventually("the page asks", Duration::from_secs(10), async || {
        host.call("browserFrame", json!({"botId": bot})).await["dialog"]["text"] == "Wrong password"
    })
    .await;
    host.call("browserControl", json!({"botId": bot, "take": false})).await;
    let left = json!({"script": "document.title + document.querySelector('input').value.length"});
    let left = says(&host, &bot, "evaluate", left).await;
    assert!(left.contains("Alert0"), "{left}");
}

#[tokio::test]
async fn a_page_that_keeps_a_password_is_closed_before_the_bot_gets_the_browser_back() {
    let Some(host) = host().await else { return };
    let (site, bot) = (site().await, host.bot("Mika", "echo").await);
    turn_on(&host, &bot).await;
    let never = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = never.local_addr().expect("an address").port();
    takes_over_at(&host, &bot, format!("{site}/stuck#{port}")).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Tab"}, {"type": "text", "text": PASSWORD}])).await;
    acts(&host, &bot, json!([{"type": "key", "key": "Enter"}])).await;
    // Kept open and never answered.
    let _asked = tokio::time::timeout(Duration::from_secs(10), never.accept()).await.expect("the page is held");
    host.call("browserControl", json!({"botId": bot, "take": false})).await;
    // Before the bot goes anywhere, which would leave that page too.
    let tabs = says(&host, &bot, "tabs", json!({"action": "list"})).await;
    assert!(!tabs.contains("/stuck"), "{tabs}");
    assert!(says(&host, &bot, "navigate", json!({"url": site})).await.contains("Title: Shop"));
}

#[tokio::test]
async fn racing_viewers_cannot_type_or_hand_back_with_each_others_or_expired_receipts() {
    let Some(host) = host().await else { return };
    let bot = host.bot("Mika", "echo").await;
    turn_on(&host, &bot).await;
    says(&host, &bot, "navigate", json!({"url":site().await})).await;
    let frame = host.call("browserFrame", json!({"botId":bot})).await;
    let take = json!({"botId":bot, "take":true, "instance":frame["instance"].as_str().expect("instance")});
    let (a, b) = tokio::join!(host.post("browserControl", &take), host.post("browserControl", &take));
    assert_ne!(a.0, b.0);
    let receipt = if a.0 { a.1 } else { b.1 };
    let lease = receipt["lease"].as_str().expect("a lease");
    let spectator = host.call("browserFrame", json!({"botId":bot})).await;
    assert_eq!(spectator["control"], "elsewhere");
    assert!(spectator.get("lease").is_none());
    let owner = host.call("browserFrame", json!({"botId":bot,"lease":lease})).await;
    assert_eq!(owner["control"], "user");
    host.refused("browserOpen", json!({"botId":bot})).await;
    host.refused("browserControl", json!({"botId":bot,"take":false})).await;
    let mut key = json!({"botId":bot, "inputs":[{"type":"key","key":"Tab"}]});
    host.refused("browserInput", key.clone()).await;
    key["lease"] = json!(lease);
    host.call("browserInput", key.clone()).await;
    let back = json!({"botId":bot,"take":false,"lease":lease});
    host.call("browserControl", back.clone()).await;
    let fresh = host.call("browserControl", take.clone()).await;
    let mut reclaim = take.clone();
    reclaim["lease"] = fresh["lease"].clone();
    let rotated = host.call("browserControl", reclaim).await;
    assert_ne!(rotated["lease"], fresh["lease"]);
    host.refused("browserControl", json!({"botId":bot,"take":false,"lease":fresh["lease"]})).await;
    assert_ne!(fresh["lease"], lease);
    host.refused("browserInput", key).await;
    host.refused("browserControl", back).await;
    host.call("browserControl", json!({"botId":bot,"take":false,"lease":rotated["lease"]})).await;
    host.call("browserStop", json!({"botId":bot})).await;
    says(&host, &bot, "navigate", json!({"url":site().await})).await;
    host.refused("browserControl", take).await;
}

#[tokio::test]
async fn a_shared_address_opens_a_fresh_tab_only_for_an_enabled_bot() {
    let cwd = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("share-{}", uuid::Uuid::new_v4()));
    let Some(host) = browser_host(Some(&cwd)).await else { return };
    let (site, bot) = (site().await, host.fixture_bot("Share", "team_agent.py", "").await);
    let share = json!({"botId":bot, "address":format!("{site}/login")});
    host.refused("browserShare", share.clone()).await;
    turn_on(&host, &bot).await;
    let rejected = host.refused("browserShare", json!({"botId":bot,"address":format!("{site}/?token=secret")})).await;
    assert!(!rejected.contains("secret"));
    assert_eq!(host.call("browserSession", json!({"botId":bot})).await["open"], false);
    host.call("browserShare", share.clone()).await;
    // A target may be announced before Chrome supplies its URL. Check the front tab and the whole set.
    let arrived = async |expected: usize| {
        common::eventually("the shared page in a new tab", Duration::from_secs(10), async || {
            let details = host.call("browserSession", json!({"botId":bot})).await;
            details["control"] == "bot"
                && details["tabs"][0]["site"] == "127.0.0.1"
                && details["tabs"]
                    .as_array()
                    .is_some_and(|tabs| tabs.len() == expected && tabs.iter().all(|tab| tab["site"] == "127.0.0.1"))
        })
        .await;
    };
    arrived(1).await;
    host.call("browserShare", share.clone()).await;
    arrived(2).await;
    let details = host.call("browserSession", json!({"botId":bot})).await;
    let instance = &details["instance"];
    let tab = &details["tabs"][1]["id"];
    host.refused("browserStop", json!({"botId":bot,"instances":{}})).await;
    host.refused("browserCloseTab", json!({"botId":bot,"instance":"stale","tab":tab})).await;
    host.refused("browserCloseTab", json!({"botId":bot,"instance":instance,"tab":"other"})).await;
    let close = json!({"botId":bot,"instance":instance,"tab":tab});
    host.call("browserCloseTab", close.clone()).await;
    arrived(1).await;
    host.refused("browserCloseTab", close).await;
    let last = json!({"botId":bot,"instance":instance,"tab":details["tabs"][0]["id"]});
    host.call("browserCloseTab", last).await;
    assert_eq!(host.call("browserSession", json!({"botId":bot})).await["open"], false);
    host.call("browserShare", share.clone()).await;
    arrived(1).await;
    let next = host.call("browserSession", json!({"botId":bot})).await;
    assert_ne!(&next["instance"], instance);
    host.refused("browserStop", json!({"botId":bot,"instances":{(bot.clone()):instance}})).await;
    host.call("browserShare", share.clone()).await;
    arrived(2).await;
    host.call("browserControl", json!({"botId":bot, "take":true})).await;
    host.refused("browserShare", share).await;
    // A restriction prevents new activity without locking the user out of shutting down.
    let sandbox = host.call("botSandbox", json!({"botId":bot})).await;
    if cfg!(unix)
        && host.call("hello", json!({})).await["sandbox"]["support"] == "full"
        && sandbox["bot"]["sandbox"]["networkUnavailable"].is_null()
    {
        host.call("setBotSandbox", json!({"botId":bot,"change":{"hold":"codync","network":"modelOnly"}})).await;
        assert_eq!(host.call("browserSession", json!({"botId":bot})).await["open"], false);
        assert!(shown(&host, &bot).await.is_object());
    }
    host.call("browserStop", json!({"botId":bot,"instances":{(bot.clone()):next["instance"]}})).await;
    drop(host);
    if cwd.exists() {
        std::fs::remove_dir_all(cwd).expect("remove project");
    }
}
