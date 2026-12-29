//! A stand-in for Chrome on the other end of the pipe: it hands out browser sessions, and says back what it was asked.
//! Its pages ask a question as they start, which only the sessions that listen by then hear.

use super::*;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

fn chrome() -> Pipe {
    let (asked, writes) = std::io::pipe().unwrap();
    let (reads, mut answers) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let (mut sessions, mut closed) = (0, Vec::new());
        let (mut holds_new_tabs, mut listening) = (false, Vec::new());
        let mut say = |message: Value| answers.write_all(format!("{message}\0").as_bytes()).is_ok();
        for message in BufReader::new(asked).split(0).map_while(Result::ok) {
            let asked: Value = serde_json::from_slice(&message).unwrap();
            let (id, session) = (&asked["id"], &asked["sessionId"]);
            let result = match asked["method"].as_str().unwrap() {
                "Browser.close" => return,
                "Target.attachToBrowserTarget" => {
                    sessions += 1;
                    json!({"sessionId": format!("root-{sessions}")})
                }
                "Target.setAutoAttach" if session.is_null() => {
                    holds_new_tabs = asked["params"]["waitForDebuggerOnStart"] == true;
                    json!({})
                }
                "Page.enable" => {
                    listening.push(session.clone());
                    json!({})
                }
                "Runtime.runIfWaitingForDebugger" | "Test.ask" => {
                    let params = json!({"type": "confirm", "message": "First?"});
                    for session in &listening {
                        say(json!({"method": "Page.javascriptDialogOpening", "sessionId": session, "params": params}));
                    }
                    json!({})
                }
                "Target.createTarget" => {
                    if asked["params"]["url"] == "https://slow" {
                        std::thread::sleep(Duration::from_millis(300));
                    }
                    say(json!({"method": "Target.targetCreated", "sessionId": session,
                        "params": {"targetInfo": {"targetId": "popup", "openerId": asked["params"]["url"]}}}));
                    let tab = asked["params"]["url"].as_str().unwrap().replace("https://", "tab-");
                    if holds_new_tabs {
                        say(
                            json!({"method": "Target.attachedToTarget", "params": {"sessionId": format!("host-on-{tab}"),
                            "targetInfo": {"targetId": tab}, "waitingForDebugger": true}}),
                        );
                    }
                    json!({"targetId": tab})
                }
                "Target.closeTarget" => {
                    closed.push(asked["params"]["targetId"].clone());
                    json!({"success": true})
                }
                "Test.closed" => json!(closed),
                // Its own tabs' news comes to the host first, then to each client.
                "Test.close" => {
                    let params = json!({"targetId": asked["params"]["targetId"]});
                    say(json!({"method": "Target.targetDestroyed", "params": params}));
                    for root in 1..=sessions {
                        let session = format!("root-{root}");
                        say(json!({"method": "Target.targetDestroyed", "sessionId": session, "params": params}));
                    }
                    json!({})
                }
                "Target.getTargets" => {
                    json!({"targetInfos": [{"targetId": "tab-a"}, {"targetId": "tab-b"}, {"targetId": "x"}]})
                }
                "Target.attachToTarget" => {
                    let child = format!("page-of-{}", session.as_str().unwrap());
                    say(json!({"method": "Target.attachedToTarget", "sessionId": session, "params": {
                        "sessionId": child, "targetInfo": {"targetId": asked["params"]["targetId"]}}}));
                    json!({"sessionId": child})
                }
                // Says what a page would while it loads, then answers.
                "Page.reload" => {
                    for event in ["Network.requestWillBeSent", "Page.loadEventFired"] {
                        say(json!({"method": event, "sessionId": session, "params": {}}));
                    }
                    json!({})
                }
                "Page.handleJavaScriptDialog" => {
                    let params = json!({"result": true, "userInput": "secret", "frameId": "f"});
                    say(json!({"method": "Page.javascriptDialogClosed", "sessionId": session, "params": params}));
                    json!({})
                }
                _ => json!({"asked": asked["params"], "on": session}),
            };
            let mut answer = json!({"id": id, "result": result});
            if !session.is_null() {
                answer["sessionId"] = session.clone();
            }
            if !say(answer) {
                return;
            }
        }
    });
    Pipe { reads, writes }
}

async fn client(board: &Switchboard) -> Socket {
    connect_async(board.address("/nowhere".into()).unwrap()).await.unwrap().0
}

async fn hear(socket: &mut Socket) -> Value {
    let message = tokio::time::timeout(Duration::from_secs(5), socket.next()).await.unwrap().unwrap().unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

async fn ask(socket: &mut Socket, request: Value) -> Value {
    socket.send(Message::text(request.to_string())).await.unwrap();
    hear(socket).await
}

#[tokio::test]
async fn each_client_has_its_own_numbers_and_sessions() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let (mut a, mut b) = (client(&board).await, client(&board).await);
    for socket in [&mut a, &mut b] {
        let answer = ask(socket, json!({"id": 1, "method": "Browser.getVersion"})).await;
        assert_eq!(answer["id"], 1, "its own number");
        assert!(answer.get("sessionId").is_none(), "its browser session is not told: {answer}");
    }
    let tab = ask(&mut a, json!({"id": 9, "method": "Target.createTarget", "params": {"url": "https://a"}})).await;
    assert_eq!(tab["result"]["targetId"], "tab-a");
    let event = ask(&mut a, json!({"id": 2, "method": "Target.attachToTarget", "params": {"targetId": "tab-a"}})).await;
    assert_eq!(event["method"], "Target.attachedToTarget");
    let page = hear(&mut a).await["result"]["sessionId"].as_str().unwrap().to_owned();
    let on_page = json!({"id": 3, "method": "Runtime.evaluate", "sessionId": page, "params": {"expression": "1"}});
    let answer = ask(&mut a, on_page.clone()).await;
    assert_eq!((&answer["sessionId"], &answer["result"]["on"]), (&json!(page), &json!(page)));
    let stolen = ask(&mut b, on_page).await;
    assert_eq!(stolen["error"]["message"], "Session with given id not found.", "another client's page");
    // Asked of the browser, Chrome would attach the client to every tab, the other clients' too.
    for method in ["Target.setAutoAttach", "Target.autoAttachRelated"] {
        let all = ask(&mut b, json!({"id": 4, "method": method, "params": {"autoAttach": true}})).await;
        assert!(all["error"]["message"].is_string(), "{method} on the browser: {all}");
    }
    let own = json!({"id": 5, "method": "Target.setAutoAttach", "sessionId": page, "params": {"autoAttach": true}});
    assert!(ask(&mut a, own).await["result"].is_object(), "a page's own frames and workers");
}

#[tokio::test]
async fn only_who_knows_the_address_gets_in_and_no_web_page() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let address = board.address("/nowhere".into()).unwrap();
    assert!(connect_async(format!("ws://127.0.0.1:{}/guess", board.port)).await.is_err());
    let mut page = address.as_str().into_client_request().unwrap();
    page.headers_mut().insert("origin", "https://example.com".parse().unwrap());
    assert!(connect_async(page).await.is_err());
    assert!(connect_async(address).await.is_ok());
}

#[tokio::test]
async fn what_the_rules_refuse_never_reaches_chrome() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let mut a = client(&board).await;
    for (method, params) in [
        ("Page.navigate", json!({"url": "file:///etc/hosts"})),
        ("Browser.close", json!({})),
        ("DOM.setFileInputFiles", json!({"files": ["/etc/hosts"]})),
    ] {
        let answer = ask(&mut a, json!({"id": 4, "method": method, "params": params})).await;
        assert!(answer["error"]["message"].is_string() && answer["id"] == 4, "{method}: {answer}");
    }
    let twice = r#"{"id":5,"method":"Page.navigate","params":{"url":"file:///etc/hosts","url":"https://a.test"}}"#;
    a.send(Message::text(twice)).await.unwrap();
    assert_eq!(hear(&mut a).await["result"]["asked"], json!({"url": "https://a.test"}), "one address, the checked one");
}

#[tokio::test]
async fn while_the_user_has_the_browser_clients_neither_read_nor_act() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let mut a = client(&board).await;
    board.hold(true);
    let read = json!({"id": 1, "method": "Runtime.evaluate", "params": {}});
    assert_eq!(ask(&mut a, read.clone()).await["error"]["message"], HELD);
    // The host acts for the user meanwhile; the client hears of the page, not of what it sends.
    board.call(Some("root-1"), "Page.reload", json!({})).await.unwrap();
    assert_eq!(hear(&mut a).await["method"], "Page.loadEventFired");
    // That a dialog closed, not what the user typed in it.
    board.call(Some("root-1"), "Page.handleJavaScriptDialog", json!({})).await.unwrap();
    let closed = hear(&mut a).await;
    assert_eq!(closed["method"], "Page.javascriptDialogClosed");
    assert_eq!(closed["params"], json!({"result": true, "userInput": "", "frameId": "f"}));
    board.hold(false);
    assert!(ask(&mut a, read).await["result"].is_object());
}

#[tokio::test]
async fn a_browser_that_ends_answers_whoever_waits() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let mut a = client(&board).await;
    let error = board.call(None, "Browser.close", json!({})).await.unwrap_err();
    assert!(error.to_string().contains("closed"), "{error}");
    board.closed().await;
    assert!(!matches!(a.next().await, Some(Ok(Message::Text(_)))), "its clients are let go");
    assert!(board.call(None, "Browser.getVersion", json!({})).await.is_err());
}

#[tokio::test]
async fn a_client_knows_only_the_tabs_it_opened() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let address = board.address("/nowhere".into()).unwrap();
    let mut a = connect_async(&address).await.unwrap().0;
    let mut b = client(&board).await;
    for (socket, url) in [(&mut a, "https://a"), (&mut b, "https://b")] {
        ask(socket, json!({"id": 1, "method": "Target.createTarget", "params": {"url": url}})).await;
        let tabs = ask(socket, json!({"id": 2, "method": "Target.getTargets"})).await;
        assert_eq!(tabs["result"]["targetInfos"], json!([{"targetId": url.replace("https://", "tab-")}]));
    }
    let taken = ask(&mut b, json!({"id": 3, "method": "Target.closeTarget", "params": {"targetId": "tab-a"}})).await;
    assert_eq!(taken["error"]["message"], "No target with given id found");
    drop(a);
    let mut again = connect_async(&address).await.unwrap().0;
    let tabs = ask(&mut again, json!({"id": 1, "method": "Target.getTargets"})).await;
    assert_eq!(tabs["result"]["targetInfos"], json!([{"targetId": "tab-a"}]), "it finds them again");
    board.retire(&address).await;
    assert!(connect_async(&address).await.is_err(), "a retired address is nobody's");
}

#[tokio::test]
async fn a_client_hears_that_its_tab_closed_and_no_other_does() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let (mut a, mut b) = (client(&board).await, client(&board).await);
    for (socket, url) in [(&mut a, "https://a"), (&mut b, "https://b")] {
        ask(socket, json!({"id": 1, "method": "Target.createTarget", "params": {"url": url}})).await;
    }
    board.call(None, "Test.close", json!({"targetId": "tab-a"})).await.unwrap();
    let told = ask(&mut a, json!({"id": 2, "method": "Browser.getVersion"})).await;
    assert_eq!((&told["method"], &told["params"]["targetId"]), (&json!("Target.targetDestroyed"), &json!("tab-a")));
    let other = ask(&mut b, json!({"id": 2, "method": "Browser.getVersion"})).await;
    assert_eq!(other["id"], 2, "another client's tab: {other}");
}

#[tokio::test]
async fn what_a_new_tab_asks_as_it_opens_is_heard_and_answered() {
    let board = Switchboard::start(chrome()).await.unwrap();
    board.follow_tabs().await.unwrap();
    board.call(None, "Target.createTarget", json!({"url": "https://a"})).await.unwrap();
    // Answered after what the host asked of the new tab.
    board.call(None, "Browser.getVersion", json!({})).await.unwrap();
    let asked = board.question("tab-a").expect("the question");
    assert_eq!(asked.params["message"], "First?");
    board.call(Some(&asked.session), "Page.handleJavaScriptDialog", json!({"accept": true})).await.unwrap();
    assert!(board.question("tab-a").is_none(), "it is answered");
}

#[tokio::test]
async fn a_question_outlives_the_client_that_heard_it_too() {
    let board = Switchboard::start(chrome()).await.unwrap();
    board.follow_tabs().await.unwrap();
    let mut a = client(&board).await;
    ask(&mut a, json!({"id": 1, "method": "Target.createTarget", "params": {"url": "https://a"}})).await;
    ask(&mut a, json!({"id": 2, "method": "Target.attachToTarget", "params": {"targetId": "tab-a"}})).await;
    let page = hear(&mut a).await["result"]["sessionId"].clone();
    ask(&mut a, json!({"id": 3, "method": "Page.enable", "sessionId": page})).await;
    let first = board.question("tab-a").expect("the question");
    board.call(Some(&first.session), "Page.handleJavaScriptDialog", json!({})).await.unwrap();
    board.call(None, "Test.ask", json!({})).await.unwrap();
    assert_eq!(hear(&mut a).await["method"], "Page.javascriptDialogOpening", "the client hears it last");
    drop(a);
    let gone = async {
        while !board.state().clients.is_empty() {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), gone).await.expect("the client is gone");
    assert!(board.question("tab-a").is_some(), "the host can still answer it");
}

#[tokio::test]
async fn retiring_an_address_ends_its_client_and_the_tab_it_was_opening() {
    let board = Switchboard::start(chrome()).await.unwrap();
    let address = board.address("/nowhere".into()).unwrap();
    let mut a = connect_async(&address).await.unwrap().0;
    ask(&mut a, json!({"id": 1, "method": "Browser.getVersion"})).await;
    let slow = json!({"id": 2, "method": "Target.createTarget", "params": {"url": "https://slow"}});
    a.send(Message::text(slow.to_string())).await.unwrap();
    while board.state().asked.is_empty() {
        tokio::task::yield_now().await;
    }
    board.retire(&address).await;
    let end = tokio::time::timeout(Duration::from_secs(5), a.next()).await.expect("its client is let go");
    assert!(!matches!(end, Some(Ok(Message::Text(_)))), "{end:?}");
    board.call(None, "Browser.getVersion", json!({})).await.unwrap();
    assert_eq!(board.call(None, "Test.closed", json!({})).await.unwrap(), json!(["tab-slow"]));
}

#[tokio::test]
async fn inspecting_tabs_keeps_the_active_tab_and_excludes_sibling_conversations() {
    let board = Switchboard::start(chrome()).await.unwrap();
    {
        let mut state = board.state();
        for (id, path) in [("a", "/chat"), ("b", "/thread"), ("c", "/chat")] {
            state.tabs.insert(id.into(), Tab { path: path.into(), url: format!("https://{id}.test") });
        }
        state.fronts.insert("/chat".into(), vec!["c".into(), "closed".into()]);
    }
    assert_eq!(
        board.pages_of("ws://local/chat"),
        vec![("c".to_owned(), "https://c.test".to_owned()), ("a".to_owned(), "https://a.test".to_owned()),]
    );
    assert_eq!(board.front("ws://local/chat").unwrap().0, "c");
    assert_eq!(board.pages_of("ws://local/thread").len(), 1);
    assert_eq!(board.pages_of("ws://local/unknown"), Vec::<(String, String)>::new());
}
