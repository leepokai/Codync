//! A computer two people use: a command may find the other one's program on its port, and a host may hear from it. Runs
//! that program as `nobody`, so only where `sudo` asks for no password (CI's computers don't).
#![cfg(unix)]

use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

/// Listens on a free port, which it prints first, then the first line of each call it gets; ends with its stdin.
const LISTENER: &str = r#"
use IO::Socket::INET; use IO::Select;
$| = 1;
my $listener = IO::Socket::INET->new(LocalAddr => "127.0.0.1", Listen => 16) or die $!;
print $listener->sockport, "\n";
my $ready = IO::Select->new($listener, \*STDIN);
while (my @ready = $ready->can_read) {
  exit if grep { $_ == \*STDIN } @ready;
  my $caller = $listener->accept or next;
  my $call = "";
  while ($call !~ /\r\n\r\n/) { sysread($caller, $call, 4096, length $call) or last }
  my ($line) = split /\r?\n/, $call;
  print $line // "", "\n";
  print $caller "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
}
"#;

/// Starts `program` as another user of this computer; none when that takes a password.
fn as_another_user(program: &str) -> Option<Command> {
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

/// The other user's program on `port`.
struct Listener {
    child: Child,
    port: String,
    calls: BufReader<ChildStdout>,
}

impl Listener {
    fn start() -> Option<Self> {
        let mut perl = as_another_user("perl")?;
        let mut child = perl.args(["-e", LISTENER]).stdout(Stdio::piped()).spawn().expect("perl starts");
        let calls = BufReader::new(child.stdout.take().expect("its output is piped"));
        let mut listener = Self { child, port: String::new(), calls };
        listener.port = listener.next_line();
        Some(listener)
    }

    /// What the next caller asked for; empty for one that only connected.
    fn next_line(&mut self) -> String {
        let mut line = String::new();
        assert_ne!(self.calls.read_line(&mut line).expect("its output"), 0, "it still listens");
        line.trim().to_owned()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

/// The data folder of a user who has run a host before.
fn home() -> PathBuf {
    let home = std::env::temp_dir().join(format!("codync-other-user-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).expect("create the test folder");
    std::fs::write(home.join("token"), "made-up").expect("write the file");
    home
}

/// Runs `codync-host` for `home`; `input` writes to its stdin, which closes when it is done.
fn run(home: &Path, args: &[&str], input: impl FnOnce(&mut ChildStdin, &mut ChildStdout)) -> Output {
    let mut child = Command::new(common::host_binary())
        .args(args)
        .env("CODYNC_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the command starts");
    let mut stdin = child.stdin.take().expect("its input is piped");
    input(&mut stdin, child.stdout.as_mut().expect("its output is piped"));
    drop(stdin);
    child.wait_with_output().expect("the command ends")
}

#[test]
fn a_command_tells_when_another_users_program_has_the_port() {
    let Some(mut other) = Listener::start() else { return };
    let (home, port) = (home(), other.port.clone());
    for args in [&["devices"][..], &["send", "--bot", "Mika", "hi"]] {
        let out = run(&home, &[args, &["--port", &port]].concat(), |_, _| {});
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(other.next_line(), "", "{args:?} called it all the same");
        assert!(said.contains(&format!("port {port} is taken by another program")), "{args:?}: {said}");
        assert!(!out.status.success(), "{args:?}: {said}");
    }
    let out = run(&home, &["status", "--port", &port], |_, _| {});
    assert_eq!(other.next_line(), "", "`status` called it all the same");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("running:   false"), "this user's host isn't: {said}");
    assert!(said.contains(&format!("port {port} is taken by another program")), "nor says why: {said}");
    let _ = std::fs::remove_dir_all(home);
}

#[tokio::test]
async fn a_command_finds_its_own_users_host_on_a_port_of_its_own() {
    let host = common::host::Host::start().await;
    let port = host.base.rsplit(':').next().expect("it ends with the port");
    for args in [&["devices"][..], &["status"], &["info"]] {
        let out = run(&host.home, args, |_, _| {});
        let said = [String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)].concat();
        assert!(out.status.success(), "{args:?}: {said}");
        if args != ["devices"] {
            assert!(said.contains(port) && said.contains("true"), "{args:?} looked elsewhere: {said}");
        }
    }
    let help = String::from_utf8(run(&host.home, &["install", "--help"], |_, _| {}).stdout).expect("text");
    assert!(help.contains(&format!("[default: {port}]")), "installed again it would move: {help}");
}

#[test]
fn the_status_line_shows_as_ever_beside_another_users_program() {
    let Some(mut other) = Listener::start() else { return };
    let home = home();
    let session = json!({"model": {"display_name": "Opus"}}).to_string();
    let out = run(&home, &["statusline", "--port", &other.port], |stdin, _| {
        stdin.write_all(session.as_bytes()).expect("it reads the session");
    });
    assert_eq!(other.next_line(), "", "the status line called it all the same");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "Opus\n");
    assert!(out.status.success() && out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn a_bots_tools_tell_when_another_users_program_has_the_port() {
    let Some(mut other) = Listener::start() else { return };
    let home = home();
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "react", "arguments": {}}});
    let mut reply = String::new();
    run(&home, &["mcp", "chat", "--bot", "b1", "--port", &other.port], |stdin, stdout| {
        writeln!(stdin, "{call}").expect("it reads the call");
        BufReader::new(stdout).read_line(&mut reply).expect("it answers");
    });
    assert_eq!(other.next_line(), "", "the tool called it all the same");
    let reply: Value = serde_json::from_str(&reply).expect("a reply");
    let said = reply["result"]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(said.contains("is taken by another program"), "{reply}");
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    let _ = std::fs::remove_dir_all(home);
}

#[tokio::test]
async fn a_host_answers_only_its_own_users_programs() {
    let Some(mut curl) = as_another_user("curl") else { return };
    let host = common::host::Host::start().await;
    let (key, url) = (format!("Authorization: Bearer {}", host.token), format!("{}/api/devices", host.base));
    let call = ["-s", "-w", "\n%{http_code}", "-H", &key, "-d", "{}", &url];
    let said = |curl: &mut Command| {
        let out = curl.args(call).output().expect("curl runs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let (theirs, own) = (said(&mut curl), said(&mut Command::new("curl")));
    assert!(own.ends_with("\n200"), "this user's own program: {own}");
    assert!(theirs.ends_with("\n403") && theirs.contains("its own user runs"), "another user's: {theirs}");
}
