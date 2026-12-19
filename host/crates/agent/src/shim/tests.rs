use super::serve;
use super::{FromShim, Hello, Spec, VERSION, frame, sockets};
use crate::acp::{Acp, Incoming};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixListener;

/// An agent that answers each request after a moment, saying first that it's on it.
const AGENT: &str = r#"
import json, sys, time
for line in sys.stdin:
    msg = json.loads(line)
    if "method" not in msg:
        continue
    print(json.dumps({"jsonrpc": "2.0", "method": "working", "params": {"on": msg["id"]}}), flush=True)
    time.sleep(float(msg["params"].get("seconds", 0)))
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": {"done": msg["id"]}}), flush=True)
"#;

fn shim_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shim-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// A shim run in this process, with [`AGENT`].
fn start_shim(dir: &Path) -> PathBuf {
    let socket = dir.join("a.sock");
    let script = dir.join("agent.py");
    std::fs::write(&script, AGENT).expect("agent script");
    let spec =
        Spec { command: format!("python3 -u {}", script.display()), cwd: dir.display().to_string(), env: vec![] };
    let (agent, listener) = serve::start(&spec, &socket).expect("shim starts");
    tokio::spawn(agent.run(listener));
    socket
}

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(libc::pid_t::try_from(pid).expect("pid"), 0) == 0 }
}

async fn until(what: impl Fn() -> bool) -> bool {
    for _ in 0..100 {
        if what() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test]
async fn a_legacy_shim_that_closed_still_hands_on_its_complete_final_replay() {
    let dir = shim_dir();
    let socket = dir.join("a.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let shim = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _attach = BufReader::new(&mut stream).lines().next_line().await.unwrap().unwrap();
        let hello = FromShim::Hello(Hello {
            version: VERSION,
            pid: 0,
            next_id: 1,
            pending: Vec::new(),
            complete: true,
            replay_boundary: false,
            acked: None,
        });
        let line = FromShim::Line {
            seq: 1,
            line: json!({"jsonrpc": "2.0", "method": "finalReply", "params": {"done": true}}).to_string(),
        };
        for message in [hello, line, FromShim::Closed] {
            stream.write_all(&frame(&message)).await.unwrap();
        }
        stream.shutdown().await.unwrap();
    });
    let mut attached = Acp::attach_with_replay(&socket, 0, None).await.expect("complete terminal replay");
    assert!(attached.acp.replaying(&attached.inbox));
    assert!(matches!(attached.inbox.recv().await, Some(Incoming::Notification { method, params })
        if method == "finalReply" && params["done"] == true));
    assert!(attached.acp.replaying(&attached.inbox), "the actor must observe the close");
    assert!(matches!(attached.inbox.recv().await, Some(Incoming::Closed { .. })));
    assert!(!attached.acp.replaying(&attached.inbox));
    shim.await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn an_agent_keeps_working_while_no_app_is_attached() {
    let dir = shim_dir();
    let socket = start_shim(&dir);
    let attached = Acp::attach(&socket, 0, None).await.expect("attach");
    let (acp, mut inbox) = (attached.acp, attached.inbox);
    let pid = acp.pid().expect("pid");
    let answer = acp.send("slow", json!({"seconds": 0.5})).await.expect("send");
    let id = answer.id();
    drop(answer);
    let (left_on, ack) = acp.detach(&mut inbox, None).await.expect("detach");
    assert_eq!(left_on, socket);
    drop(acp);
    drop(inbox);
    // It answers while no app is there.
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(alive(pid), "the agent outlives the app that left");

    let again = Acp::attach(&socket, ack, Some(id)).await.expect("attach again");
    assert_eq!(again.acp.pid(), Some(pid));
    let answer = again.answer.expect("the answer no app read is still owed");
    assert_eq!(answer.response().await.expect("answer")["done"], id);
    // Its next request doesn't reuse an id the agent has seen.
    let next = again.acp.send("slow", json!({})).await.expect("send");
    assert!(next.id() > id);
    assert_eq!(next.response().await.expect("answer")["done"], id + 1);
    // What it said while no app was there arrives, once.
    let mut inbox = again.inbox;
    let mut seen = Vec::new();
    while let Ok(Incoming::Notification { params, .. }) = inbox.try_recv() {
        seen.push(params["on"].as_i64().expect("id"));
    }
    assert!(seen.contains(&id) || ack > 0, "{seen:?}");
    assert_eq!(seen.iter().filter(|on| **on == id).count(), usize::from(seen.contains(&id)));

    again.acp.kill().await;
    crate::acp::stopped().await;
    assert!(until(|| !alive(pid)).await, "kill stops the agent");
    assert!(until(|| sockets(&dir).is_empty()).await, "the shim removes its socket");
}

#[tokio::test]
async fn an_app_that_lets_its_agent_go_without_detaching_stops_it() {
    let dir = shim_dir();
    let socket = start_shim(&dir);
    let attached = Acp::attach(&socket, 0, None).await.expect("attach");
    let pid = attached.acp.pid().expect("pid");
    assert!(alive(pid));
    drop(attached);
    assert!(until(|| !alive(pid)).await, "the agent stops with its link");
    assert!(until(|| sockets(&dir).is_empty()).await);
}

/// A crash runs no drop: the connection just ends. The agent stays for the next app, which starts where the last
/// one said it had handled, and no further back.
#[tokio::test]
async fn an_app_that_crashed_comes_back_to_its_agent() {
    use super::{FromShim, ToShim, VERSION, frame};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let dir = shim_dir();
    let socket = start_shim(&dir);
    let stream = tokio::net::UnixStream::connect(&socket).await.expect("connect");
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "slow", "params": {}}).to_string();
    for msg in [ToShim::Attach { version: VERSION, ack: 0 }, ToShim::Line { line: ask }] {
        write.write_all(&frame(&msg)).await.expect("write");
    }
    let mut pid = 0;
    let mut last = 0;
    while last < 2 {
        let line = lines.next_line().await.expect("read").expect("a line");
        match serde_json::from_str::<FromShim>(&line).expect("a shim message") {
            FromShim::Hello(hello) => pid = hello.pid,
            FromShim::Line { seq, .. } => last = seq,
            _ => {}
        }
    }
    write.write_all(&frame(&ToShim::Ack { ack: 2 })).await.expect("ack");
    write.flush().await.expect("flush");
    drop((lines, write));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(alive(pid), "the agent outlives the app that crashed");

    let behind = Acp::attach(&socket, 1, None).await.err().expect("a record behind what the shim was told");
    assert!(format!("{behind:#}").contains("handled more"), "{behind:#}");
    let again = Acp::attach(&socket, 2, None).await.expect("attach again");
    assert_eq!(again.acp.pid(), Some(pid));
    again.acp.kill().await;
    crate::acp::stopped().await;
    assert!(until(|| !alive(pid)).await);
}

#[tokio::test]
async fn kill_stops_a_detached_agent() {
    let dir = shim_dir();
    let socket = start_shim(&dir);
    let attached = Acp::attach(&socket, 0, None).await.expect("attach");
    let (acp, mut inbox) = (attached.acp, attached.inbox);
    let pid = acp.pid().expect("pid");
    acp.detach(&mut inbox, None).await.expect("detach");
    drop(acp);
    assert!(alive(pid));
    super::kill(&socket).await;
    assert!(until(|| !alive(pid)).await);
    assert!(until(|| sockets(&dir).is_empty()).await);
}

#[tokio::test]
async fn an_agent_that_quits_leaves_its_last_words() {
    let dir = shim_dir();
    let socket = dir.join("q.sock");
    let spec = Spec { command: "echo signed out >&2; exit 3".into(), cwd: dir.display().to_string(), env: vec![] };
    let (agent, listener) = serve::start(&spec, &socket).expect("shim starts");
    tokio::spawn(agent.run(listener));
    // Before it ends and after: an app that attaches once it's gone still learns how it went.
    for wait in [0, 500] {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let mut attached = Acp::attach(&socket, 0, None).await.expect("attach");
        let closed = tokio::time::timeout(Duration::from_secs(10), attached.inbox.recv()).await.expect("it ends");
        let Some(Incoming::Closed { stderr_tail }) = closed else { panic!("{closed:?}") };
        assert_eq!(stderr_tail, "signed out");
        if wait > 0 {
            break;
        }
        // The first app it told is the last: start another shim for the second.
        let (agent, listener) = serve::start(&spec, &socket).expect("shim starts");
        tokio::spawn(agent.run(listener));
    }
}

#[tokio::test]
async fn an_agent_that_cant_start_says_why() {
    let dir = shim_dir();
    let spec = Spec { command: "true".into(), cwd: dir.join("missing").display().to_string(), env: vec![] };
    let error = serve::start(&spec, &dir.join("b.sock")).err().expect("no such folder");
    assert!(format!("{error:#}").contains("starting `true`"), "{error:#}");
}

/// Like an adapter in the OS sandbox: it runs its CLI in a session of its own and can't note it. It never exits by
/// itself, so its time runs out.
#[tokio::test]
async fn what_an_adapter_runs_in_another_session_stops_with_it() {
    let dir = shim_dir();
    let socket = dir.join("s.sock");
    let script = dir.join("adapter.py");
    let adapter = "import subprocess, time\n\
        cli = subprocess.Popen(['sleep', '120'], start_new_session=True)\n\
        open('cli.pid', 'w').write(str(cli.pid))\n\
        time.sleep(120)\n";
    std::fs::write(&script, adapter).expect("adapter script");
    let spec = Spec { command: format!("python3 {}", script.display()), cwd: dir.display().to_string(), env: vec![] };
    let (agent, listener) = serve::start(&spec, &socket).expect("shim starts");
    tokio::spawn(agent.run(listener));
    let noted = || std::fs::read_to_string(dir.join("cli.pid")).unwrap_or_default().parse::<u32>().ok();
    assert!(until(|| noted().is_some()).await, "the adapter runs its CLI");
    let cli = noted().expect("a pid");
    assert!(alive(cli));
    super::kill(&socket).await;
    // Ended by then; whoever adopted it may still have to reap it.
    assert!(until(|| !alive(cli)).await, "it stops with its adapter");
    assert!(sockets(&dir).is_empty(), "neither a socket nor a record is left");
}
