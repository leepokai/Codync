//! `codync-host workflow-script`: the child that runs one workflow script under a memory cap.

#![cfg(target_os = "linux")]
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A thread started after the memory cap can fail to map its stack and abort the child,
/// so the child must have no other thread while it waits for its request.
#[test]
fn the_script_child_runs_on_one_thread() {
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_codync-host")).canonicalize().expect("host binary");
    let mut child = Command::new(&exe)
        .arg("workflow-script")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the script child");
    let proc = std::path::PathBuf::from(format!("/proc/{}", child.id()));
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::read_link(proc.join("exe")).ok().as_ref() != Some(&exe) {
        assert!(Instant::now() < deadline, "the child never started the host binary");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(500));
    let threads = std::fs::read_to_string(proc.join("status"))
        .expect("read the child's status")
        .lines()
        .find_map(|line| line.strip_prefix("Threads:").map(|n| n.trim().parse::<u32>().expect("thread count")))
        .expect("a Threads line");

    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(br#"{"script":"const n = 1 + 1;","payload":"{}","calls":[]}"#).expect("send the request");
    drop(stdin);
    let out = child.wait_with_output().expect("wait for the child");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let reply: serde_json::Value = serde_json::from_slice(&out.stdout).expect("a JSON reply");
    assert!(reply["error"].is_null(), "{reply}");
    assert_eq!(threads, 1);
}
