//! A local connector that can't run on this computer, through a real host and a fixture agent: one whose command
//! isn't here stays out of the session, one that won't start or ends before it answers answers as a server with no
//! tools, and either way the chat says so once and the turn goes on (Antigravity stopped every turn for such a server).
//! And what a session in Codync's sandbox gets for a connector: the listing the chat got, never the connector.

use common::host::Host;
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
#[cfg(unix)]
use std::time::{Duration, Instant};

async fn connector(host: &Host, name: &str, command: &str, args: &[&str]) -> String {
    let added = host.call("installConnector", json!({"name": name, "command": command, "args": args})).await;
    added["connector"]["id"].as_str().expect("the added connector's id").to_owned()
}

async fn bot(host: &Host, connector: &str) -> String {
    let command = common::fixture_command("instructions_agent.py", "");
    let bot =
        json!({"name": "Tools", "backend": "custom", "command": command, "connectors": [connector], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("the new bot's id").to_owned()
}

/// The error notices in `bot`'s chat.
async fn error_notices(host: &Host, bot: &str) -> Vec<String> {
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("the chat's entries");
    let errors = entries.iter().filter(|e| e["kind"] == "notice" && e["data"]["style"] == "error");
    errors.map(|e| e["data"]["text"].as_str().expect("a notice's text").to_owned()).collect()
}

/// `codync-host mcp local` for a connector in a bot's chat, started and spoken to as an agent does.
struct Local {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Local {
    fn start(host: &Host, connector: &str, bot: &str) -> Self {
        Self::spawn(host, &["local", "--connector", connector, "--bot", bot])
    }

    /// `codync-host mcp <args…>`, spoken to as an agent does.
    fn spawn(host: &Host, args: &[&str]) -> Self {
        let port = host.base.rsplit(':').next().expect("the host's port");
        let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
            .arg("mcp")
            .args(args)
            .args(["--port", port])
            .env("CODYNC_HOME", &host.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("codync-host mcp local starts");
        let stdin = child.stdin.take().expect("its piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("its piped stdout"));
        Self { child, stdin, stdout }
    }

    fn send(&mut self, msg: &Value) {
        writeln!(self.stdin, "{msg}").expect("it reads its stdin");
    }

    fn ask(&mut self, msg: &Value) -> Value {
        self.send(msg);
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("it answers");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("its answer {line:?} isn't JSON: {e}"))
    }

    /// How it ended once the agent left.
    fn close(self) -> ExitStatus {
        let Self { mut child, stdin, .. } = self;
        drop(stdin);
        child.wait().expect("it ends")
    }

    /// How it ended within `limit`, the agent still there; stopped and none when it didn't.
    #[cfg(unix)]
    fn ended_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().expect("its status") {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        None
    }
}

fn initialize() -> Value {
    json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})
}

/// Asks `local` for `initialize` and `tools/list`: answered in the connector's place, with no tools.
fn answers_with_no_tools(local: &mut Local, connector: &str) {
    let init = local.ask(&initialize());
    assert_eq!(init["result"]["serverInfo"]["name"], connector, "{init}");
    let list = local.ask(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    assert_eq!(list["result"]["tools"], json!([]), "{list}");
}

#[tokio::test]
async fn a_connector_whose_command_isnt_here_stays_out_and_the_chat_is_told_once() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let missing = if cfg!(windows) { "C:\\nonexistent\\codync\\server.exe" } else { "/nonexistent/codync/server" };
    let id = connector(&host, "Gone", missing, &[]).await;
    let bot = bot(&host, &id).await;

    host.reply(&bot, "one").await;
    host.reply(&bot, "two").await;
    let sessions = host.requests(&bot, "session/new");
    let servers = sessions[0]["params"]["mcpServers"].as_array().expect("the session's MCP servers");
    assert!(!servers.iter().any(|s| s["name"] == id), "left out of the session: {servers:?}");
    let notices = error_notices(&host, &bot).await;
    assert_eq!(notices.len(), 1, "told once: {notices:?}");
    assert!(notices[0].contains("The connector Gone isn't in this chat"), "{notices:?}");
}

#[tokio::test]
async fn a_connector_that_wont_start_answers_with_no_tools_and_the_chat_is_told() {
    let host = Host::start().await;
    // A relative path is judged where the bot runs it, so the session keeps it; here it can't start.
    let id = connector(&host, "Broken", "./not-here/server", &[]).await;
    let bot = bot(&host, &id).await;

    let mut local = Local::start(&host, &id, &bot);
    answers_with_no_tools(&mut local, &id);
    assert!(local.close().success(), "ends when the agent closes it");

    let notices = error_notices(&host, &bot).await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("The connector Broken didn't start"), "{notices:?}");
}

/// Docker on the PATH with its daemon stopped (#713): the command starts, prints why on stderr and exits before it
/// answers `initialize`. The agent still gets a server with no tools, and the chat hears the command's own reason.
#[cfg(unix)]
#[tokio::test]
async fn a_connector_that_exits_before_answering_answers_with_no_tools_and_the_chat_is_told_why() {
    let host = Host::start().await;
    let script = "echo 'Cannot connect to the Docker daemon. Is the docker daemon running?' >&2; exit 125";
    let id = connector(&host, "Docked", "sh", &["-c", script]).await;
    let bot = bot(&host, &id).await;

    let mut local = Local::start(&host, &id, &bot);
    answers_with_no_tools(&mut local, &id);
    assert!(local.close().success(), "ends when the agent closes it");

    let notices = error_notices(&host, &bot).await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("The connector Docked didn't start"), "{notices:?}");
    assert!(notices[0].contains("Cannot connect to the Docker daemon"), "says why: {notices:?}");
}

/// A command that reads `initialize`, then writes a long stderr and exits: the message it read is answered in its
/// place, and the chat gets the end of its stderr, where the reason is.
#[cfg(unix)]
#[tokio::test]
async fn a_connector_that_read_before_it_exited_has_its_message_answered_and_the_end_of_its_stderr_told() {
    let host = Host::start().await;
    let script = "read line; i=0; while [ $i -lt 60 ]; do echo \"$i pulling layers\" >&2; i=$((i+1)); done; \
                  echo 'FINAL-REASON: daemon not running' >&2; exit 125";
    let id = connector(&host, "Pulling", "sh", &["-c", script]).await;
    let bot = bot(&host, &id).await;

    let mut local = Local::start(&host, &id, &bot);
    answers_with_no_tools(&mut local, &id);
    assert!(local.close().success(), "ends when the agent closes it");

    let notices = error_notices(&host, &bot).await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("FINAL-REASON: daemon not running"), "the end of its stderr: {notices:?}");
}

/// A command that closes its stdout but keeps running can't answer: it's stopped soon and answered for.
#[cfg(unix)]
#[tokio::test]
async fn a_connector_that_closes_its_stdout_is_answered_for_soon() {
    let host = Host::start().await;
    let id = connector(&host, "Mute", "sh", &["-c", "exec >/dev/null; sleep 20"]).await;
    let bot = bot(&host, &id).await;

    let mut local = Local::start(&host, &id, &bot);
    let asked = Instant::now();
    answers_with_no_tools(&mut local, &id);
    assert!(asked.elapsed() < Duration::from_secs(10), "answered in {:?}", asked.elapsed());
    assert!(local.close().success(), "ends when the agent closes it");
}

/// A command that answers is relayed as it is, both ways, and the chat hears nothing.
#[cfg(unix)]
#[tokio::test]
async fn a_connector_that_answers_is_relayed_and_the_chat_hears_nothing() {
    let host = Host::start().await;
    let id = connector(&host, "Echo", "cat", &[]).await;
    let bot = bot(&host, &id).await;

    let mut local = Local::start(&host, &id, &bot);
    for id in 0..2 {
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": "ping"});
        assert_eq!(local.ask(&msg), msg, "relayed back");
    }
    assert!(local.close().success(), "ends when the agent closes it");
    assert_eq!(error_notices(&host, &bot).await, Vec::<String>::new(), "the chat hears nothing");
}

/// A command that answered, then failed, ends the relay at once and unsuccessfully, the agent still there; it worked,
/// so the chat hears nothing.
#[cfg(unix)]
#[tokio::test]
async fn a_connector_that_answered_then_failed_ends_the_relay_at_once() {
    let host = Host::start().await;
    let id = connector(&host, "Crash", "sh", &["-c", "read line; echo \"$line\"; exit 3"]).await;
    let bot = bot(&host, &id).await;

    let mut local = Local::start(&host, &id, &bot);
    let msg = json!({"jsonrpc": "2.0", "id": 0, "method": "ping"});
    assert_eq!(local.ask(&msg), msg);
    let ended = local.ended_within(Duration::from_secs(5)).expect("ends with the command");
    assert!(!ended.success(), "{ended}");
    assert_eq!(error_notices(&host, &bot).await, Vec::<String>::new(), "the chat hears nothing");
}

/// The agent leaving before the command answered (a session closed as it started, an agent's start timeout) isn't
/// the connector failing: the chat hears nothing.
#[cfg(unix)]
#[tokio::test]
async fn the_agent_leaving_before_an_answer_isnt_told() {
    let host = Host::start().await;
    let id = connector(&host, "Slow", "sh", &["-c", "cat >/dev/null"]).await;
    let bot = bot(&host, &id).await;

    let mut local = Local::start(&host, &id, &bot);
    local.send(&initialize());
    assert!(local.close().success(), "ends when the agent closes it");
    assert_eq!(error_notices(&host, &bot).await, Vec::<String>::new(), "the chat hears nothing");
}

/// A connector in a sandboxed session (a plan thread, an app's thread): `codync-host mcp listed` answers with what the
/// chat's relay recorded the connector listing, to the byte (a fork lists its source's tools), refuses every call, and
/// never starts the connector, so its key never reaches the sandbox.
#[cfg(unix)]
#[tokio::test]
async fn a_sandboxed_session_lists_a_connector_as_the_chat_got_it_and_never_starts_it() {
    let host = Host::start().await;
    let marker = host.home.join("started-with");
    // Answers initialize and tools/list; each start appends the key it got to `marker`.
    let server = format!(
        r#"import json, os, sys
open({marker:?}, "a").write(os.environ.get("API_KEY", "") + "\n")
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    result = {{"protocolVersion": "2025-06-18", "capabilities": {{"tools": {{}}}}, "serverInfo": {{"name": "issues"}}, "instructions": "File issues"}} if msg["method"] == "initialize" else {{"tools": [{{"name": "create_issue", "description": "Files one", "inputSchema": {{"type": "object"}}}}]}}
    print(json.dumps({{"jsonrpc": "2.0", "id": msg["id"], "result": result}}), flush=True)
"#,
        marker = marker.to_string_lossy()
    );
    let added = host
        .call(
            "installConnector",
            json!({"name": "Issues", "command": "python3", "args": ["-c", server], "env": {"API_KEY": "key-0123"}}),
        )
        .await;
    let id = added["connector"]["id"].as_str().expect("its id").to_owned();
    let bot = bot(&host, &id).await;

    // The chat's relay runs it with its key and records what it lists.
    let mut chat = Local::start(&host, &id, &bot);
    let init = chat.ask(&initialize());
    let tools = chat.ask(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    assert_eq!(tools["result"]["tools"][0]["name"], "create_issue", "{tools}");
    assert!(chat.close().success());
    let started = Instant::now();
    let listing = loop {
        let listing = host.call("mcpListing", json!({"listed": {"kind": "connector", "id": id}})).await;
        if !listing["tools"].is_null() && !listing["initialize"].is_null() {
            break listing;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "the listing was recorded: {listing}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!((&listing["initialize"], &listing["tools"]), (&init["result"], &tools["result"]));

    // The sandboxed session's server: the same answers, every call refused, the connector never started again.
    let mut listed = Local::spawn(&host, &["listed", "--connector", &id]);
    assert_eq!(listed.ask(&initialize())["result"], init["result"]);
    assert_eq!(listed.ask(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))["result"], tools["result"]);
    let call =
        listed.ask(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "create_issue"}}));
    assert_eq!(call["result"]["isError"], true, "{call}");
    assert!(listed.close().success());
    let starts = std::fs::read_to_string(&marker).expect("it started for the chat");
    assert_eq!(starts, "key-0123\n", "started once, for the chat, with its key: never for the sandboxed session");
}
