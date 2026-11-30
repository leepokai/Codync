#![allow(clippy::unwrap_used, reason = "test code: a panic is the failure report")]

use super::*;
use crate::screen::tests::retina;
use crate::screen::viewer::{IceConfig, IceServer};
use std::sync::mpsc as sync_mpsc;
use tokio::sync::broadcast;

fn screen() -> Arc<Screen> {
    let (events, _) = broadcast::channel(8);
    Arc::new(Screen::new(Some(true), events))
}

fn status_line(params: &Value) -> String {
    format!("{}\n", json!({"jsonrpc": "2.0", "method": "status", "params": params}))
}

/// Connects a fake helper that reports `status`, once the host has applied it.
async fn connect_helper(screen: &Arc<Screen>, status: &Value) -> UnixStream {
    let (link, mut peer) = UnixStream::pair().unwrap();
    tokio::spawn(run_link(screen.clone(), link));
    let sent = peer.write_all(status_line(status).as_bytes()).await;
    sent.unwrap();
    for _ in 0..50 {
        if screen.status.locked().capture {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    peer
}

/// Another thread holding the status lock, as a status update in progress does.
struct StatusLock {
    checked: sync_mpsc::Receiver<bool>,
    release: sync_mpsc::Sender<()>,
    thread: std::thread::JoinHandle<()>,
}

/// Returns once the lock is held; the thread then watches whether anyone holds the link lock.
fn hold_status_lock(screen: &Arc<Screen>) -> StatusLock {
    let (held, holding) = sync_mpsc::channel();
    let (checked, checking) = sync_mpsc::channel();
    let (release, releasing) = sync_mpsc::channel();
    let thread = std::thread::spawn({
        let screen = screen.clone();
        move || {
            let _status = screen.status.locked();
            held.send(()).unwrap();
            let protected = (0..100).any(|_| {
                let taken = screen.link.try_lock().is_err();
                if !taken {
                    std::thread::sleep(Duration::from_millis(5));
                }
                taken
            });
            checked.send(protected).unwrap();
            // A timeout also releases the lock if an assertion fails.
            let _ = releasing.recv_timeout(Duration::from_secs(3));
        }
    });
    holding.recv_timeout(Duration::from_secs(1)).unwrap();
    StatusLock { checked: checking, release, thread }
}

impl StatusLock {
    /// Whether the link lock was held while the status lock was.
    fn link_was_held(&self) -> bool {
        self.checked.recv_timeout(Duration::from_secs(1)).unwrap()
    }

    fn release(self) {
        self.release.send(()).unwrap();
        self.thread.join().unwrap();
    }
}

async fn wait_for_replacement(screen: &Screen, old_id: u64) {
    for _ in 0..50 {
        if screen.link().unwrap().id != old_id && screen.status.locked().capture {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn helper_roundtrip_over_the_socket() {
    let screen = screen();
    let peer = connect_helper(&screen, &json!({"platform": "test", "capture": true, "displays": [retina()]})).await;
    let (observed_tx, mut observed_rx) = mpsc::unbounded_channel();
    // Fake helper records the host's ICE configuration.
    tokio::spawn(async move {
        let (rd, mut wr) = peer.into_split();
        let mut lines = BufReader::new(rd).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            let m: Value = serde_json::from_str(&l).unwrap();
            observed_tx.send(m.clone()).unwrap();
            if m["method"] == "answer" {
                let connected = json!({"jsonrpc": "2.0", "method": "session", "params": {"session": m["params"]["session"], "state": "connected"}});
                let written = wr.write_all(format!("{connected}\n").as_bytes()).await;
                written.unwrap();
            }
            let res = json!({"jsonrpc": "2.0", "id": m["id"], "result": {"sdp": format!("answer to {}", m["params"]["sdp"].as_str().unwrap_or_default())}});
            wr.write_all(format!("{res}\n").as_bytes()).await.unwrap();
        }
    });
    let local = screen.prepare("local", IceConfig::default(), false).unwrap();
    let res = screen.offer("local", "offer", local["session"].as_str().unwrap(), None).await.unwrap();
    assert_eq!(res["sdp"], "answer to offer");
    assert_eq!(screen.state()["viewers"], 1);
    assert!(matches!(
        screen.sessions.locked()[local["session"].as_str().unwrap()].state,
        super::super::ViewerState::Connected
    ));
    assert_eq!(screen.state()["displays"][0]["name"], "Built-in");
    let direct = observed_rx.recv().await.unwrap();
    assert_eq!(direct["params"]["iceServers"], json!([]));
    assert_eq!(direct["params"]["maxBitrateBps"], 16_000_000);
    let config = IceConfig {
        ice_servers: vec![IceServer {
            urls: vec!["turn:turn.cloudflare.com:3478?transport=udp".into()],
            username: Some("u".into()),
            credential: Some("p".into()),
        }],
        ..IceConfig::default()
    };
    screen.takeover("phone", true);
    let prepared = screen.prepare("phone", config, false).unwrap();
    screen.session_closed(res["session"].as_str().unwrap());
    assert_eq!(screen.state()["userControl"], true, "renewal keeps takeover while the replacement is pending");
    let id = prepared["session"].as_str().unwrap();
    assert!(screen.offer("other", "offer", id, None).await.is_err());
    screen.offer("phone", "offer", id, None).await.unwrap();
    let remote = observed_rx.recv().await.unwrap();
    assert_eq!(remote["params"]["iceServers"], prepared["iceServers"]);
    assert_eq!(remote["params"]["maxBitrateBps"], 4_000_000);
    assert_eq!(remote["params"]["maxFramerate"], 30);
    screen.sessions.locked().get_mut(id).unwrap().ice.expires_at = 0;
    assert!(screen.offer("phone", "offer", id, None).await.is_err());
}

#[tokio::test]
async fn replacing_a_helper_ends_its_socket_and_private_signaling() {
    use futures::StreamExt as _;
    use tokio::io::AsyncReadExt as _;
    let screen = screen();
    let status = json!({"capture": true, "trickle": true});
    let mut first_peer = connect_helper(&screen, &status).await;
    let prepared = screen.prepare("phone", IceConfig::default(), true).unwrap();
    let session = prepared["session"].as_str().unwrap();
    let mut candidates = screen.candidates(session, "phone").unwrap().boxed();
    let ready = candidates.next().await;
    assert_eq!(ready.unwrap()["type"], "ready");
    let old_id = screen.link().unwrap().id;
    let _second_peer = connect_helper(&screen, &status).await;
    let mut buffer = [0; 1];
    let closed = tokio::time::timeout(Duration::from_secs(1), first_peer.read(&mut buffer)).await;
    assert_eq!(closed.unwrap().unwrap(), 0, "the old helper must stop media when its socket ends");
    let ended = tokio::time::timeout(Duration::from_secs(1), candidates.next()).await;
    assert!(ended.unwrap().is_none());
    assert!(!screen.owns_session(session, "phone"));
    assert_ne!(screen.link().unwrap().id, old_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn helper_replacement_cannot_overtake_an_in_progress_status_update() {
    use std::io::Write as _;
    let screen = screen();
    let first_peer = connect_helper(&screen, &json!({"capture": true, "trickle": true})).await;
    let old_id = screen.link().unwrap().id;
    let (second, mut second_peer) = UnixStream::pair().unwrap();
    let sent = second_peer.write_all(status_line(&json!({"capture": true, "trickle": true})).as_bytes()).await;
    sent.unwrap();
    let mut first_peer = first_peer.into_std().unwrap();
    first_peer.set_nonblocking(false).unwrap();
    let status_lock = hold_status_lock(&screen);
    first_peer.write_all(status_line(&json!({"capture": false, "trickle": false})).as_bytes()).unwrap();
    let protected = status_lock.link_was_held();
    tokio::spawn(run_link(screen.clone(), second));
    status_lock.release();
    assert!(protected, "the previous helper must hold its generation until the update completes");
    wait_for_replacement(&screen, old_id).await;
    assert_ne!(screen.link().unwrap().id, old_id);
    assert!(screen.status.locked().trickle, "the replacement's capability must win");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn preparing_a_viewer_uses_one_helper_generation_and_its_capabilities() {
    let screen = screen();
    let _first_peer = connect_helper(&screen, &json!({"capture": true, "trickle": true})).await;
    let old_id = screen.link().unwrap().id;
    let (second, mut second_peer) = UnixStream::pair().unwrap();
    let sent = second_peer.write_all(status_line(&json!({"capture": true, "trickle": false})).as_bytes()).await;
    sent.unwrap();
    let status_lock = hold_status_lock(&screen);
    let preparing = std::thread::spawn({
        let screen = screen.clone();
        move || screen.prepare("phone", IceConfig::default(), true)
    });
    let protected = status_lock.link_was_held();
    tokio::spawn(run_link(screen.clone(), second));
    status_lock.release();
    let prepared = preparing.join().unwrap().unwrap();
    assert!(protected, "replacement must wait until preparation stores the helper generation");
    assert_eq!(prepared["trickle"], true);
    wait_for_replacement(&screen, old_id).await;
    assert!(!screen.owns_session(prepared["session"].as_str().unwrap(), "phone"));
    let fresh = screen.prepare("phone", IceConfig::default(), true).unwrap();
    assert_eq!(fresh["trickle"], false);
}

#[cfg(target_os = "linux")]
#[test]
fn a_helper_that_keeps_exiting_is_retried_less_often_and_reported_once_per_streak() {
    let mut restarts = Restarts::default();
    let waits: Vec<u64> = (0..6).map(|_| restarts.next_wait().as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 30]);
    let quick = Duration::from_secs(1);
    assert!(!restarts.exited(quick));
    assert!(!restarts.exited(quick));
    assert!(restarts.exited(quick), "the third quick exit starts the streak");
    assert!(!restarts.exited(quick), "a streak is reported once");
    let waits: Vec<u64> = (0..3).map(|_| restarts.next_wait().as_secs()).collect();
    assert_eq!(waits, [60, 120, 120]);
    assert!(!restarts.exited(Duration::from_mins(1)), "running a while ends the streak");
    assert_eq!(restarts.next_wait().as_secs(), 30);
    assert!(!restarts.exited(quick));
    assert!(!restarts.exited(quick));
    assert!(restarts.exited(quick), "a new streak is reported again");
}

#[cfg(target_os = "linux")]
fn proc_stat_is_terminated(stat: &str) -> bool {
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.trim_start().bytes().next())
        .is_some_and(|state| matches!(state, b'Z' | b'X' | b'x'))
}

#[cfg(target_os = "linux")]
fn is_terminated(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 probes process existence without sending a signal.
    if unsafe { libc::kill(pid, 0) } != 0 {
        return true;
    }
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return true;
    };
    proc_stat_is_terminated(&stat)
}

#[cfg(target_os = "linux")]
#[test]
fn zombie_proc_stat_is_treated_as_terminated() {
    assert!(proc_stat_is_terminated("1234 (sleep) Z 1 1234 1234 0 -1 0 0 0"));
    assert!(proc_stat_is_terminated("1234 (weird ) name) X 1 1234"));
    assert!(!proc_stat_is_terminated("1234 (sleep) S 1 1234 1234 0 -1 0 0 0"));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn linux_helper_command_sets_parent_death_signal_and_exits_with_parent() {
    struct Cleanup {
        pid: Option<libc::pid_t>,
        pid_file: Option<std::path::PathBuf>,
    }
    impl Drop for Cleanup {
        fn drop(&mut self) {
            if let Some(pid) = self.pid {
                // SAFETY: best-effort cleanup of test child pid if still alive on panic.
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
            if let Some(path) = &self.pid_file {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    const MODE_ENV: &str = "CODYNC_TEST_HELPER_PDEATHSIG_MODE";
    const PID_FILE_ENV: &str = "CODYNC_TEST_HELPER_PDEATHSIG_PID_FILE";
    if std::env::var(MODE_ENV).ok().as_deref() == Some("parent_abort") {
        let pid_file = std::env::var_os(PID_FILE_ENV).expect("pid file env");
        let child = helper_command(std::path::Path::new("sleep")).arg("60").spawn().unwrap();
        std::fs::write(pid_file, child.id().unwrap().to_string()).unwrap();
        std::process::abort();
    }

    // 1. Verify PR_GET_PDEATHSIG on the spawned child's main thread equals SIGTERM (when python3 is present).
    if let Ok(out) = helper_command(std::path::Path::new("python3"))
        .args([
            "-c",
            "import ctypes; libc=ctypes.CDLL('libc.so.6'); sig=ctypes.c_int(0); rc=libc.prctl(2, ctypes.byref(sig)); assert rc == 0; print(sig.value)",
        ])
        .output()
        .await
        && out.status.success()
    {
        let sig: libc::c_int = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        assert_eq!(sig, libc::SIGTERM);
    }

    // 2. Verify an abrupt parent abort kills the spawned helper child instead of orphaning it to PID 1.
    let exe = std::env::current_exe().unwrap();
    let test_name = format!(
        "{}::linux_helper_command_sets_parent_death_signal_and_exits_with_parent",
        module_path!().strip_prefix("codync_host::").unwrap_or(module_path!())
    );
    let pid_file = std::env::temp_dir().join(format!("codync-pdeathsig-{}.pid", uuid::Uuid::new_v4()));
    let mut cleanup = Cleanup { pid: None, pid_file: Some(pid_file.clone()) };
    let output = tokio::process::Command::new(&exe)
        .args(["--exact", &test_name])
        .env(MODE_ENV, "parent_abort")
        .env(PID_FILE_ENV, &pid_file)
        .output()
        .await
        .unwrap();
    assert!(!output.status.success(), "parent should have aborted");
    let child_pid: libc::pid_t = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    cleanup.pid = Some(child_pid);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if is_terminated(child_pid) {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "child {child_pid} survived parent abort as an orphan");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
