//! Shared by the end-to-end tests.

pub mod adapter;
pub mod git;
pub mod host;
pub mod steer;

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The seed of the cloud key a test host trusts for device certificates.
pub const TEST_CLOUD_SEED: [u8; 32] = [9; 32];

fn test_cloud_key() -> String {
    use base64::Engine as _;
    let key = ed25519_dalek::SigningKey::from_bytes(&TEST_CLOUD_SEED).verifying_key();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.as_bytes())
}

/// The variable whose folders lead a test host's search path, ahead of the login shell's PATH (which leads its own
/// PATH): a stub CLI goes in a folder named here, or a real one of the same name on the computer wins over it.
pub const PATH_FIRST: &str = "CODYNC_PATH_FIRST";

/// The JSON lines a fixture agent finished writing to its log `file` (none before it started). It may be writing the
/// next one right now, and a read can see a part of it: that line isn't logged until its newline is there.
pub fn json_lines(file: &Path) -> Vec<serde_json::Value> {
    let log = std::fs::read_to_string(file).unwrap_or_default();
    let whole = log.split_inclusive('\n').filter(|line| line.ends_with('\n'));
    whole.map(|line| serde_json::from_str(line).expect("a fixture agent logs JSON lines")).collect()
}

/// The `codync-host` binary under test: Cargo and nextest name it at run time for the host's integration tests.
pub fn host_binary() -> std::ffi::OsString {
    std::env::var_os("CARGO_BIN_EXE_codync-host").expect("run under cargo test or nextest, which name the host binary")
}

/// Runs `codync-host serve` for `home` until it answers: the process and its base URL. A port
/// picked here is only free for a moment; when something else takes it before the host binds, the
/// host exits and this starts it again on another one.
pub async fn serve(home: &Path) -> (Child, String) {
    serve_with(home, &[]).await
}

/// [`serve`] with `env` on top of the test host's own.
pub async fn serve_with(home: &Path, env: &[(&str, &std::ffi::OsStr)]) -> (Child, String) {
    serve_on(home, env, None).await
}

/// [`serve_with`] on `port` when given: a restarted host keeps its port, as an installed one does, so what its
/// agents' Codync servers (`codync-host mcp … --port`) call still reaches it.
pub async fn serve_on(home: &Path, env: &[(&str, &std::ffi::OsStr)], port: Option<u16>) -> (Child, String) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let _ = std::fs::create_dir_all(home);
    // The host logs to stdout (`tracing`) and panics to stderr: both go to one file.
    let log = home.join("host.log");
    let mut last = String::new();
    loop {
        let port = port.unwrap_or_else(|| {
            std::net::TcpListener::bind("127.0.0.1:0").expect("free port").local_addr().expect("port").port()
        });
        let base = format!("http://127.0.0.1:{port}");
        let mut child = Command::new(host_binary())
            .args(["serve", "--bind", "127.0.0.1", "--port", &port.to_string()])
            .env("CODYNC_HOME", home)
            .env("CODYNC_CLOUD", "off")
            // Pairing checks the phone's account: tests sign certificates with `TEST_CLOUD_SEED`.
            .env("CODYNC_DEVICE_CERT_KEY", test_cloud_key())
            // A test host leaves the computer's agent CLIs and the user's logins alone.
            .env("CODYNC_AGENT_CHECKS", "off")
            // And the computer's credential store: its key goes with `home`, so no test can leave one behind.
            .env("CODYNC_VAULT", "folder")
            // And no agent outlives a stopped test host: its turns resume as a crash's do (`agent_kept_e2e` turns shims on).
            .env("CODYNC_AGENT_SHIMS", "off")
            // And runs no agent in the OS sandbox: the scripted agents log into the folder they work in, which a
            // plan thread's sandbox keeps read only (codync-sandbox's own tests and the upstream check cover it).
            .env("CODYNC_SANDBOX", "off")
            // And reads itself as online, so an agent's failure never depends on the machine's network
            // (`fallback::network`); `fallback_network_e2e` points it elsewhere.
            .env("CODYNC_NET_PROBE", format!("127.0.0.1:{port}"))
            // And keeps a plan thread's throwaway copies with `home`, out of the computer's cache folder.
            .env("CODYNC_PLAN_COPIES", home.join("plan-copies"))
            .envs(env.iter().copied())
            .stdout(output(&log))
            .stderr(output(&log))
            .spawn()
            .expect("start the host");
        while child.try_wait().expect("host state").is_none() {
            match ready(&base, home).await {
                Ok(()) => return (child, base),
                Err(e) => last = e,
            }
            if Instant::now() >= deadline {
                // Nobody else holds it yet: left running, it outlives the test.
                stop(&mut child);
                panic!("{}", not_started(&log, &last));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(Instant::now() < deadline, "{}", not_started(&log, &last));
    }
}

/// The end of `log` a test host appends to; nowhere when it can't be opened.
fn output(log: &Path) -> Stdio {
    std::fs::OpenOptions::new().create(true).append(true).open(log).map_or_else(|_| Stdio::null(), Stdio::from)
}

/// Why a test host didn't answer: the last readiness check's error and the end of the host's log.
fn not_started(log: &Path, last: &str) -> String {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let tail = lines[lines.len().saturating_sub(30)..].join("\n");
    format!("host didn't start; last readiness check: {last}\n--- host log ---\n{tail}")
}

/// Whether `base` is this home's host: on a reused port another test's host answers `/health` too.
pub async fn ready(base: &str, home: &Path) -> Result<(), String> {
    let token = std::fs::read_to_string(home.join("token")).map_err(|e| format!("no token yet: {e}"))?;
    let res = reqwest::Client::new()
        .get(format!("{base}/events?since=0&client=test"))
        .bearer_auth(token.trim())
        .timeout(Duration::from_secs(1))
        .send()
        .await
        .map_err(|e| format!("{e:?}"))?;
    res.status().is_success().then_some(()).ok_or_else(|| format!("status {}", res.status()))
}

/// Stops a test host the way launchd does (SIGTERM), so it shuts down its own
/// children: a SIGKILL would orphan whatever it had running, such as a harness
/// sign-in check (`cursor-agent status` then spins forever). Kills it after 20 s, this
/// test's own limit (launchd gives `HOST_EXIT`, 40 s): an agent's background program keeps the host
/// waiting its whole 10 s exit grace.
pub fn stop(child: &mut Child) {
    // Windows has no signal to ask with, and Git Bash's `kill` reads the number as one of its own process ids, so it
    // can end another process (the test runner itself): there the child is killed at once.
    let signalled = cfg!(unix) && Command::new("kill").arg(child.id().to_string()).status().is_ok_and(|s| s.success());
    let deadline = Instant::now() + if signalled { Duration::from_secs(20) } else { Duration::ZERO };
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Removes `folder` once nothing holds it: Windows refuses while an agent still has it open, as one does for a moment
/// after its host is killed (#603).
pub fn remove_dir(folder: &Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while let Err(error) = std::fs::remove_dir_all(folder) {
        if !folder.exists() {
            return;
        }
        assert!(Instant::now() < deadline, "couldn't remove {}: {error}", folder.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Starts `program` as another user of this computer, `nobody`; none (and said so) where that takes a password. CI's
/// computers ask for none.
#[cfg(unix)]
pub fn as_another_user(program: &str) -> Option<Command> {
    let sudo = |program: &str| {
        let mut sudo = Command::new("sudo");
        sudo.args(["-n", "-u", "nobody", program]).current_dir("/").stdin(Stdio::piped());
        sudo
    };
    if sudo("true").stderr(Stdio::null()).status().is_ok_and(|status| status.success()) {
        return Some(sudo(program));
    }
    eprintln!("skipped: starting a program as another user takes a password here");
    None
}

/// Kills process `pid` at once.
pub fn kill(pid: &str) {
    let mut command = Command::new(if cfg!(windows) { "taskkill" } else { "kill" });
    if cfg!(windows) {
        command.args(["/F", "/PID", pid])
    } else {
        command.args(["-KILL", pid])
    };
    command.status().expect("run the kill command");
}

/// Sends signal `name` (`-STOP`, `-KILL`, …) to process `pid`.
#[cfg(unix)]
pub fn signal(name: &str, pid: &str) {
    assert!(Command::new("kill").args([name, pid]).status().expect("kill runs").success());
}

/// Whether process `pid` still runs.
pub fn alive(pid: &str) -> bool {
    if cfg!(windows) {
        // Exits with success either way; a match is a row of its quoted fields.
        let listed = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"]).output();
        return String::from_utf8_lossy(&listed.expect("run tasklist").stdout).contains(&format!("\"{pid}\""));
    }
    Command::new("kill").args(["-0", pid]).stderr(Stdio::null()).status().expect("run kill").success()
}

/// Waits until `done` holds, checking every 100 ms; fails naming `what` after `within`.
pub async fn eventually(what: &str, within: Duration, mut done: impl AsyncFnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !done().await {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Whether `prompt` is of a chat that was woken for what came of its talks and work (`team::conclusion`).
pub fn wakes(prompt: &str) -> bool {
    prompt.contains("<codync_note kind=\"report_due\"") && prompt.contains("<record with=")
}

/// Python as the test machine names it.
pub fn python() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

/// Whether the test machine lacks Python, which a test of a Python fixture then skips.
pub fn python_missing() -> bool {
    let missing = Command::new(python()).arg("--version").output().is_err();
    if missing {
        eprintln!("skipping: Python not available");
    }
    missing
}

/// The agent command that runs a Python fixture (quoted for `sh -c` / `cmd /c`). UTF-8 mode makes it read the host's
/// UTF-8 the way real agents do: Windows Python reads pipes in the ANSI code page, turning a `”` into a lone surrogate.
pub fn python_agent(script: &Path) -> String {
    let path = script.display().to_string();
    if cfg!(windows) {
        format!("{} -X utf8 -u \"{path}\"", python())
    } else {
        format!("{} -X utf8 -u '{}'", python(), path.replace('\'', "'\\''"))
    }
}

/// The agent command that runs the Python fixture `fixture` (in `tests/fixtures`) with `args`.
pub fn fixture_command(fixture: &str, args: &str) -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(fixture);
    format!("{} {args}", python_agent(&script))
}

/// A shell command that runs until `file` is there, two minutes at most.
pub fn until_there(file: &Path) -> String {
    let wait = "import os, sys, time; [time.sleep(.05) for _ in range(2400) if not os.path.exists(sys.argv[1])]";
    format!("{} -c \"{wait}\" \"{}\"", python(), file.display())
}

/// The command of a program that listens on `port` of this computer until it's stopped.
pub fn port_server(port: u16) -> String {
    fixture_command("port_server.py", &port.to_string())
}

/// Claude Code's status line reports `five_hour` percent of its 5-hour window used, resetting in an hour.
pub async fn claude_statusline(base: &str, token: &str, five_hour: f64) {
    let resets_at =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("the clock is past 1970").as_secs()
            + 3600;
    let response = reqwest::Client::new()
        .post(format!("{base}/ingest/statusline"))
        .bearer_auth(token)
        .json(
            &serde_json::json!({"rate_limits": {"five_hour": {"used_percentage": five_hour, "resets_at": resets_at}}}),
        )
        .send()
        .await
        .expect("the request reaches the server");
    assert!(response.status().is_success());
}

/// What a client holds after the event stream's catch-up: `{"rev", "bots": [...], "entries": [...]}`,
/// the newest row per id. Reads until the stream goes quiet.
pub async fn snapshot(base: &str, token: &str) -> serde_json::Value {
    use futures::StreamExt as _;
    let res = reqwest::Client::new()
        .get(format!("{base}/events?since=0&client=test"))
        .bearer_auth(token)
        .send()
        .await
        .expect("open the event stream");
    let mut body = res.bytes_stream();
    let mut buf = String::new();
    let (mut rev, mut bots, mut entries) = (serde_json::Value::Null, Vec::<serde_json::Value>::new(), Vec::new());
    while let Ok(Some(Ok(chunk))) = tokio::time::timeout(Duration::from_millis(300), body.next()).await {
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(i) = buf.find('\n') {
            let line: String = buf.drain(..=i).collect();
            let Some(event) = line
                .trim_end()
                .strip_prefix("data:")
                .and_then(|data| serde_json::from_str::<serde_json::Value>(data.trim_start()).ok())
            else {
                continue;
            };
            let (rows, row) = match event["type"].as_str() {
                Some("hello") => {
                    rev = event["rev"].clone();
                    continue;
                }
                Some("bot") => (&mut bots, event["bot"].clone()),
                Some("entry") => (&mut entries, event["entry"].clone()),
                _ => continue,
            };
            rows.retain(|r| r["id"] != row["id"]);
            rows.push(row);
        }
    }
    serde_json::json!({"rev": rev, "bots": bots, "entries": entries})
}

/// How many routine runs still hold a session in `home`'s store: the host keeps each as a
/// `lane.session.<bot>@<bot>/routine-<run>` row (`store::model::run_session_key`) and forgets
/// it when the run ends.
pub fn routine_sessions(home: &Path) -> i64 {
    rusqlite::Connection::open(home.join("codync.db"))
        .and_then(|db| {
            db.query_row("SELECT COUNT(*) FROM kv WHERE k GLOB 'lane.session.*/routine-*'", [], |r| r.get(0))
        })
        .expect("read the host's store")
}

/// Bot `name`'s own folder in `home`'s store: where its agent runs, and a fixture agent logs.
pub fn folder(home: &Path, name: &str) -> std::path::PathBuf {
    let db = rusqlite::Connection::open(home.join("codync.db")).expect("read the host's store");
    let sql =
        "SELECT json_extract(config, '$.cwd') FROM bots WHERE json_extract(config, '$.name') = ?1 AND deleted = 0";
    let cwd: String = db.query_row(sql, [name], |r| r.get(0)).expect("a bot of that name");
    cwd.into()
}

/// Bot `id` in a [`snapshot`] (which also holds the lead bot every host makes).
pub fn bot<'a>(sync: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    sync["bots"].as_array().and_then(|bots| bots.iter().find(|b| b["id"] == id)).expect("the bot is in the snapshot")
}

#[cfg(test)]
mod tests {
    use super::json_lines;
    use serde_json::json;

    #[test]
    fn a_line_a_fixture_agent_is_still_writing_is_not_read_yet() {
        let file = std::env::temp_dir().join(format!("codync-json-lines-{}.jsonl", uuid::Uuid::new_v4()));
        assert!(json_lines(&file).is_empty(), "no log yet");
        std::fs::write(&file, "{\"text\": \"first\"}\n{\"text\": \"sec").expect("write the log");
        let halfway = json_lines(&file);
        std::fs::write(&file, "{\"text\": \"first\"}\n{\"text\": \"second\"}\n").expect("write the log");
        let whole = json_lines(&file);
        std::fs::remove_file(&file).expect("remove the log");
        assert_eq!(halfway, [json!({"text": "first"})]);
        assert_eq!(whole, [json!({"text": "first"}), json!({"text": "second"})]);
    }
}
