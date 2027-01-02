use super::*;
use crate::node::Woke;
use crate::node::testing::agent;
use crate::types::Connector;
use serde_json::json;
use std::path::PathBuf;
use std::time::Instant;

/// Two computers in one network: desk (which created it) and laptop.
async fn pair(name: &str) -> (PathBuf, Node, Node) {
    let root = std::env::temp_dir().join(format!("codync-network-calls-{name}-{}", wire::random_hex(8)));
    let (desk, _) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
    desk.create("desk").expect("a network");
    desk.set_agents([agent("lead")]);
    let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
    laptop.set_agents([agent("coder")]);
    laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
    desk.peers().await.expect("the desk hears the laptop");
    (root, desk, laptop)
}

async fn end(root: PathBuf, nodes: [Node; 2]) {
    for node in nodes {
        node.shutdown().await;
    }
    let _ = std::fs::remove_dir_all(root);
}

fn caller() -> Caller {
    Caller { agent: "lead".into(), session: "turn-1".into() }
}

/// Answers every call on `node` by echoing its op and args, with `size` bytes of data.
fn serve_echo(node: &Node, size: usize) {
    let mut calls = node.calls().expect("the first taker");
    tokio::spawn(async move {
        while let Some(mut call) = calls.recv().await {
            let data: Vec<u8> = (0..size).map(|i| u8::try_from(i % 251).expect("below 251")).collect();
            call.chunk(&data).await.expect("chunks go");
            let result =
                json!({"op": call.op, "args": call.args, "computer": call.computer, "caller": call.caller.agent});
            call.done(result).await.expect("done goes");
        }
    });
}

#[tokio::test]
async fn a_call_brings_back_its_result_and_data_of_any_size() {
    let (root, desk, laptop) = pair("echo").await;
    serve_echo(&laptop, 3 * 1024 * 1024 + 17);
    let started = Instant::now();
    let calling = desk.call("laptop", Call::new(caller(), "read", json!({"path": "/srv"}))).await.expect("taken");
    let (result, data) = calling.finish(10 * 1024 * 1024).await.expect("answered");
    tracing::info!(elapsed = ?started.elapsed(), "a 3 MB answer");
    assert_eq!(result, json!({"op": "read", "args": {"path": "/srv"}, "computer": "desk", "caller": "lead"}));
    assert_eq!(data.len(), 3 * 1024 * 1024 + 17);
    assert!(data.iter().enumerate().all(|(i, b)| usize::from(*b) == i % 251), "the bytes come in order");
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn an_answer_larger_than_the_caller_takes_is_cut_off() {
    let (root, desk, laptop) = pair("large").await;
    serve_echo(&laptop, 2 * wire::MAX_CHUNK);
    let calling = desk.call("laptop", Call::new(caller(), "read", json!({}))).await.expect("taken");
    assert_eq!(calling.finish(1000).await, Err(CallError::TooLarge(1000)));
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn a_computer_that_takes_no_calls_refuses_them_and_a_failure_says_why() {
    let (root, desk, laptop) = pair("refuse").await;
    let refused = desk.call("laptop", Call::new(caller(), "read", json!({}))).await.err();
    assert_eq!(refused, Some(CallError::Refused("this computer doesn't take calls".into())));

    let mut calls = laptop.calls().expect("the first taker");
    assert!(laptop.calls().is_none(), "one taker per node");
    tokio::spawn(async move {
        while let Some(call) = calls.recv().await {
            call.fail("no grant for lead@desk").await.expect("the failure goes");
        }
    });
    let calling = desk.call("laptop", Call::new(caller(), "read", json!({}))).await.expect("taken");
    assert_eq!(calling.finish(100).await, Err(CallError::Failed("no grant for lead@desk".into())));
    assert!(matches!(desk.call("nowhere", Call::new(caller(), "read", json!({}))).await, Err(CallError::Refused(_))));
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn the_called_computer_hears_when_a_call_is_cancelled() {
    let (root, desk, laptop) = pair("cancel").await;
    let mut calls = laptop.calls().expect("the first taker");
    let (heard_tx, heard) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let mut call = calls.recv().await.expect("a call");
        call.chunk(b"started").await.expect("a chunk");
        let cancelled = call.cancelled();
        let _ = tokio::time::timeout(Duration::from_secs(10), cancelled).await;
        let _ = heard_tx.send((call.id.clone(), asked(&call).await));
    });
    let mut calling = desk.call("laptop", Call::new(caller(), "bash", json!({}))).await.expect("taken");
    assert_eq!(calling.next().await, Ok(Frame::Chunk(b"started".to_vec())));
    let id = calling.id().to_owned();
    calling.cancel().await;
    let heard = tokio::time::timeout(Duration::from_secs(10), heard).await.expect("heard in time").ok();
    assert_eq!(heard, Some((id, true)), "heard as a cancel, not only as a caller gone");
    let running = locked(&laptop.inner.running).len();
    assert_eq!(running, 0, "an ended call isn't kept as running");
    end(root, [desk, laptop]).await;
}

/// Whether `call` was cancelled by its caller: the cancel comes on a stream of its own, a moment after the caller
/// stopped reading.
async fn asked(call: &IncomingCall) -> bool {
    for _ in 0..50 {
        if call.cancel_asked() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test]
async fn a_caller_that_only_stops_listening_is_no_cancel() {
    let (root, desk, laptop) = pair("dropped").await;
    let mut calls = laptop.calls().expect("the first taker");
    let (heard_tx, heard) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let mut call = calls.recv().await.expect("a call");
        call.chunk(b"started").await.expect("a chunk");
        let _ = tokio::time::timeout(Duration::from_secs(10), call.cancelled()).await;
        let _ = heard_tx.send(asked(&call).await);
    });
    let mut calling = desk.call("laptop", Call::new(caller(), "bash", json!({}))).await.expect("taken");
    assert_eq!(calling.next().await, Ok(Frame::Chunk(b"started".to_vec())));
    drop(calling);
    let heard = tokio::time::timeout(Duration::from_secs(15), heard).await.expect("heard in time");
    assert_eq!(heard.ok(), Some(false));
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn two_calls_with_one_id_from_one_computer_cant_both_be_taken() {
    let (root, desk, laptop) = pair("same-id").await;
    let _calls = laptop.calls().expect("the first taker");
    let take = || laptop.inner.call_taker(desk.id(), "same", &caller(), "read", &json!({}));
    assert!(take().is_ok(), "the first is taken");
    assert!(take().is_err(), "the second is refused before the first goes on to run");
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn a_connection_a_letter_finds_stale_stays_open_for_a_call_running_on_it() {
    let (root, desk, laptop) = pair("stale").await;
    let mut calls = laptop.calls().expect("the first taker");
    let (go_tx, go) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let mut call = calls.recv().await.expect("a call");
        call.chunk(b"one").await.expect("a chunk");
        let _ = go.await;
        call.chunk(b"two").await.expect("a chunk after the letter gave up");
        call.done(json!("ok")).await.expect("done");
    });
    let mut calling = desk.call("laptop", Call::new(caller(), "bash", json!({}))).await.expect("taken");
    assert_eq!(calling.next().await, Ok(Frame::Chunk(b"one".to_vec())));
    // A letter's request times out meanwhile, and the desk forgets the connection.
    let conn = desk.inner.open(laptop.id()).expect("a kept connection");
    desk.inner.forget(&conn);
    let _ = go_tx.send(());
    assert_eq!(calling.next().await, Ok(Frame::Chunk(b"two".to_vec())));
    assert_eq!(calling.next().await, Ok(Frame::Done(json!("ok"))));
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn a_computer_that_wakes_says_how_many_calls_it_cut() {
    let (root, desk, laptop) = pair("woke").await;
    // It has asked the desk too: neither opens another connection, so the call goes over the one kept.
    laptop.peers().await.expect("the laptop hears the desk");
    let mut calls = laptop.calls().expect("the first taker");
    let calling = desk.call("laptop", Call::new(caller(), "bash", json!({}))).await.expect("taken");
    let _running = calls.recv().await.expect("a call");
    assert_eq!(*desk.woke().borrow(), None, "it hasn't slept");
    let slept = Duration::from_mins(1);
    desk.inner.let_go(slept);
    assert_eq!(*desk.woke().borrow(), Some(Woke { slept, connections: 1, calls: 1 }));
    assert!(matches!(calling.finish(0).await, Err(CallError::Lost(_))));
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn a_computer_that_is_away_fails_the_call_at_once() {
    let (root, desk, laptop) = pair("away").await;
    laptop.shutdown().await;
    let started = Instant::now();
    let away = desk.call("laptop", Call::new(caller(), "read", json!({}))).await.err();
    assert_eq!(away, Some(CallError::Away("laptop".into())));
    assert!(started.elapsed() < Duration::from_secs(30), "no outbox: {:?}", started.elapsed());
    end(root, [desk, laptop]).await;
}

#[tokio::test]
async fn the_list_says_whether_a_computer_answered_the_last_call() {
    let (root, desk, laptop) = pair("list").await;
    serve_echo(&laptop, 0);
    let online = || desk.directory().iter().any(|peer| peer.name == "laptop" && peer.online);
    desk.inner.saw(laptop.inner.me(), None);
    assert!(!online());
    desk.call("laptop", Call::new(caller(), "read", json!({}))).await.expect("taken");
    assert!(online(), "it took a call");
    laptop.shutdown().await;
    desk.call("laptop", Call::new(caller(), "read", json!({}))).await.err().expect("away");
    assert!(!online(), "a call found it away");
    end(root, [desk, laptop]).await;
}

/// Phase 0 spike: what a computer from before calls does with one. It can't read the request (an unknown `type`),
/// so it closes the stream without a word, which the caller reads as too old.
#[tokio::test]
async fn a_request_a_computer_cant_read_ends_with_no_answer() {
    let (root, desk, laptop) = pair("old").await;
    let conn = desk.inner.open(laptop.id()).expect("a kept connection");
    let (mut send, mut recv) = conn.open_bi().await.expect("a stream");
    send.write_all(br#"{"type":"somethingNewer","id":"x"}"#).await.expect("written");
    send.finish().expect("finished");
    let answer = tokio::time::timeout(Duration::from_secs(10), wire::read_frame(&mut recv)).await.expect("in time");
    assert!(matches!(answer, Ok(None)), "the stream ends empty");
    end(root, [desk, laptop]).await;
}

/// Phase 0 spike: how fast a large answer travels directly (`cargo test -p codync-network -- --ignored --nocapture`).
#[tokio::test]
#[ignore = "a measurement, not a check"]
async fn measure_a_100_mb_answer() {
    let (root, desk, laptop) = pair("speed").await;
    serve_echo(&laptop, 100 * 1024 * 1024);
    let started = Instant::now();
    let calling = desk.call("laptop", Call::new(caller(), "copy", json!({}))).await.expect("taken");
    let (_, data) = calling.finish(200 * 1024 * 1024).await.expect("answered");
    let secs = started.elapsed().as_secs_f64();
    println!("100 MB in {secs:.2} s ({:.0} MB/s)", data.len() as f64 / secs / 1e6);
    end(root, [desk, laptop]).await;
}
