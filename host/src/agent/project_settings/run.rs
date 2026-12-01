//! `codync-host mcp project`: one server of a project's `.mcp.json`, started for a bot's chat in the project folder.
//! Its stdin and stdout are the agent's; what it writes to stderr is kept (the last [`TAIL`] bytes) and passed on.
//! When it can't start, or ends before it ever answered, the host is told (`projectMcpFailed`) and the chat says so:
//! a project server never just goes missing.

use anyhow::{Context as _, Result};
use codync_agent::project_mcp::expand;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};

/// How much of the server's stderr goes with a failure.
const TAIL: usize = 1500;

/// The wrapper's variable holding the server's `env` (a JSON object, `${VAR}`s not filled in yet), so its values
/// stay off the command line.
pub const SERVER_ENV: &str = "CODYNC_PROJECT_MCP_ENV";

/// What `codync-host mcp project` was started with.
pub struct Args {
    pub bot: String,
    pub name: String,
    pub port: u16,
    pub dir: PathBuf,
    /// The server's command and its arguments, `${VAR}`s not filled in yet.
    pub command: Vec<String>,
}

/// Where a project server failed (`projectMcpFailed`' `stage`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// It couldn't be started.
    Start,
    /// It ended before it ever answered.
    Exit,
}

pub async fn serve(args: Args) -> Result<()> {
    let (program, mut child) = command(&args)?;
    let spawned =
        child.stdin(Stdio::inherit()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            report(&args, Stage::Start, &format!("couldn't start {program}: {error}")).await;
            return Err(error).context("starting the project's MCP server");
        }
    };
    let answered = Arc::new(AtomicBool::new(false));
    let out = tokio::spawn(pump_stdout(child.stdout.take().context("piped stdout")?, answered.clone()));
    let err = tokio::spawn(stderr_tail(child.stderr.take().context("piped stderr")?));
    let status = child.wait().await?;
    let _ = out.await;
    let tail = tokio::time::timeout(Duration::from_secs(2), err).await.ok().and_then(Result::ok).unwrap_or_default();
    if let Some(why) = failure(status.code(), answered.load(Ordering::Relaxed), &tail) {
        report(&args, Stage::Exit, &why).await;
    }
    Ok(())
}

/// The server's program, as named, and its command, `${VAR}`s filled in from the environment, run in the project.
fn command(args: &Args) -> Result<(String, tokio::process::Command)> {
    command_with_env(args, std::env::var(SERVER_ENV).ok().as_deref())
}

/// Builds the command using the JSON-encoded server `env`, resolving the program on the server's `PATH` when set.
fn command_with_env(args: &Args, server_env: Option<&str>) -> Result<(String, tokio::process::Command)> {
    let var = |name: &str| std::env::var(name).ok();
    let mut extra = Vec::new();
    if let Some(raw) = server_env {
        let env: BTreeMap<String, String> = serde_json::from_str(raw).context("reading the server's env")?;
        for (key, value) in env {
            extra.push((key, expand(&value, var)));
        }
    }
    let server_path = extra
        .iter()
        .rfind(|(key, _)| if cfg!(windows) { key.eq_ignore_ascii_case("PATH") } else { key == "PATH" })
        .map(|(_, value)| value.as_str());
    let mut words = args.command.iter().map(|w| expand(w, var));
    let program = words.next().context("no command")?;
    let resolved = codync_agent::shell::program_in(&program, server_path);
    let mut child = tokio::process::Command::new(resolved);
    child.args(words).current_dir(&args.dir).env_remove(SERVER_ENV);
    for (key, value) in extra {
        child.env(key, value);
    }
    Ok((program, child))
}

/// Passes the server's stdout on to the agent; `answered` once it wrote anything.
async fn pump_stdout(mut from: impl AsyncRead + Unpin, answered: Arc<AtomicBool>) {
    let mut to = tokio::io::stdout();
    let mut buf = vec![0; 64 * 1024];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0 || to.write_all(&buf[..n]).await.is_err() || to.flush().await.is_err() {
            break;
        }
        answered.store(true, Ordering::Relaxed);
    }
}

/// Passes the server's stderr on, and gives its last [`TAIL`] bytes once it ends.
async fn stderr_tail(mut from: impl AsyncRead + Unpin) -> String {
    let mut tail = Vec::new();
    let mut to = tokio::io::stderr();
    let mut buf = vec![0; 8 * 1024];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let _ = to.write_all(&buf[..n]).await;
        tail.extend_from_slice(&buf[..n]);
        if tail.len() > TAIL {
            tail.drain(..tail.len() - TAIL);
        }
    }
    String::from_utf8_lossy(&tail).trim().to_owned()
}

/// Why a server that ended with `code` (none: a signal) failed, with its stderr's `tail`; none when it didn't. Only a
/// server that never answered failed to start: one that did, then ended (the session closing its pipes, the agent
/// ending it), worked.
fn failure(code: Option<i32>, answered: bool, tail: &str) -> Option<String> {
    let code = code.filter(|_| !answered)?;
    let how = format!("it exited with code {code}");
    Some(if tail.is_empty() { how } else { format!("{how}: {tail}") })
}

/// Tells the host, which puts it in the chat. A host that can't be reached leaves it in the log.
async fn report(args: &Args, stage: Stage, error: &str) {
    let token = std::fs::read_to_string(crate::service::data_dir().join("token")).unwrap_or_default();
    let body = json!({"botId": args.bot, "name": args.name, "stage": stage, "error": error});
    let sent = crate::mcp::host_call(args.port, token.trim(), "projectMcpFailed", &body, Duration::from_secs(10)).await;
    if let Err(error) = sent {
        tracing::warn!(error = format!("{error:#}"), "couldn't tell the host a project MCP server failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_server_that_never_answered_failed() {
        assert_eq!(failure(None, false, ""), None, "ended by a signal: the agent closing the session");
        assert_eq!(failure(Some(1), true, "broken pipe"), None, "answered, then ended with the session");
        assert_eq!(failure(Some(0), true, ""), None);
        assert_eq!(failure(Some(0), false, "").as_deref(), Some("it exited with code 0"));
        assert_eq!(
            failure(Some(1), false, "Error: Cannot find module './db.js'").as_deref(),
            Some("it exited with code 1: Error: Cannot find module './db.js'")
        );
    }

    #[test]
    fn server_path_wins_over_the_hosts_path() {
        let dir = std::env::temp_dir().join(format!("codync-project-mcp-path-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (bin, file) = if cfg!(windows) { ("cmd", dir.join("cmd.exe")) } else { ("sh", dir.join("sh")) };
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let args = Args { bot: "b".into(), name: "s".into(), port: 1, dir: dir.clone(), command: vec![bin.into()] };
        let sep = if cfg!(windows) { ";" } else { ":" };
        let env = json!({"PATH": format!("{}{sep}${{PATH}}", dir.display())}).to_string();
        let (program, cmd) = command_with_env(&args, Some(&env)).unwrap();
        assert_eq!(program, bin);
        assert_eq!(cmd.as_std().get_program(), file.as_os_str());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
