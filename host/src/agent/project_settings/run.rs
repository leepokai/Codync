//! `codync-host mcp project`: one server of a project's `.mcp.json`, started for a bot's chat in the project folder.
//! Its stdin and stdout are the agent's; what it writes to stderr is kept (the last [`TAIL`] bytes) and passed on.
//! When it can't start, or ends before it ever answered or with a failure, the host is told (`projectMcpFailed`) and
//! the chat says so: a project server never just goes missing.

use anyhow::{Context as _, Result};
use codync_agent::project_mcp::expand;
use serde_json::json;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// How much of the server's stderr goes with a failure.
const TAIL: usize = 1500;

/// What `codync-host mcp project` was started with.
pub struct Args {
    pub bot: String,
    pub name: String,
    pub port: u16,
    pub dir: PathBuf,
    /// `KEY=value` pairs of the server's `env`, `${VAR}`s not filled in yet.
    pub env: Vec<String>,
    /// The server's command and its arguments, `${VAR}`s not filled in yet.
    pub command: Vec<String>,
}

pub async fn serve(args: Args) -> Result<()> {
    let var = |name: &str| std::env::var(name).ok();
    let mut words = args.command.iter().map(|w| expand(w, var));
    let program = words.next().context("no command")?;
    let mut child = tokio::process::Command::new(codync_agent::shell::program(&program));
    child.args(words).current_dir(&args.dir);
    for pair in &args.env {
        if let Some((key, value)) = pair.split_once('=') {
            child.env(key, expand(value, var));
        }
    }
    let spawned =
        child.stdin(Stdio::inherit()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            report(&args, &format!("couldn't start {program}: {error}")).await;
            return Err(error).context("starting the project's MCP server");
        }
    };
    let answered = Arc::new(AtomicBool::new(false));
    let mut stdout = child.stdout.take().context("piped stdout")?;
    let mut stderr = child.stderr.take().context("piped stderr")?;
    let seen = answered.clone();
    let out = tokio::spawn(async move {
        let mut to = tokio::io::stdout();
        let mut buf = vec![0; 64 * 1024];
        while let Ok(n) = stdout.read(&mut buf).await {
            if n == 0 || to.write_all(&buf[..n]).await.is_err() || to.flush().await.is_err() {
                break;
            }
            seen.store(true, Ordering::Relaxed);
        }
    });
    let err = tokio::spawn(async move {
        let mut tail = Vec::new();
        let mut to = tokio::io::stderr();
        let mut buf = vec![0; 8 * 1024];
        while let Ok(n) = stderr.read(&mut buf).await {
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
    });
    let status = child.wait().await?;
    let _ = out.await;
    let tail = tokio::time::timeout(Duration::from_secs(2), err).await.ok().and_then(Result::ok).unwrap_or_default();
    // Killed by a signal (the agent ending the session) is no failure; an exit before any answer, or a failing code,
    // is.
    let failed =
        status.code().is_some_and(|code| code != 0) || (status.code() == Some(0) && !answered.load(Ordering::Relaxed));
    if failed {
        let how = status.code().map_or_else(|| "it stopped".to_owned(), |code| format!("it exited with code {code}"));
        let why = if tail.is_empty() { how } else { format!("{how}: {tail}") };
        report(&args, &why).await;
    }
    Ok(())
}

/// Tells the host, which puts it in the chat. A host that can't be reached leaves it in the log.
async fn report(args: &Args, error: &str) {
    let token = std::fs::read_to_string(crate::service::data_dir().join("token")).unwrap_or_default();
    let body = json!({"botId": args.bot, "name": args.name, "error": error});
    let sent = crate::mcp::host_call(args.port, token.trim(), "projectMcpFailed", &body, Duration::from_secs(10)).await;
    if let Err(error) = sent {
        tracing::warn!(error = format!("{error:#}"), "couldn't tell the host a project MCP server failed");
    }
}
