//! One Claude Code process in `stream-json` mode: lines written to its stdin, lines read from its stdout, and the
//! control channel on both (`control_request` / `control_response`, either side asking).

use super::launch_files::{self, Files};
use crate::LockExt;
use crate::acp::exit::{STDERR_FLUSH, STDERR_TAIL_LINES, push_tail};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{Mutex, mpsc, oneshot};

/// How long a control request waits for Claude Code's answer.
const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);

/// What Claude Code said, in order.
#[derive(Debug)]
pub enum Out {
    /// A line of its stream (anything but the control channel's answers).
    Line(Value),
    /// It exited, with its code and the last lines it wrote to stderr.
    Exited { code: Option<i32>, stderr: String },
}

type Controls = Mutex<HashMap<String, oneshot::Sender<std::result::Result<Value, String>>>>;

/// Claude Code answered a control request with an error (`set_model` of a model it doesn't have).
#[derive(Debug)]
pub struct Refused {
    subtype: String,
    error: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Claude Code refused {}: {}", self.subtype, self.error)
    }
}

impl std::error::Error for Refused {}

pub struct Process {
    stdin: Mutex<Option<ChildStdin>>,
    /// Claude Code and everything it starts (its MCP servers), stopped as one tree.
    tree: Arc<Mutex<crate::process::Process>>,
    controls: Arc<Controls>,
    next: AtomicU64,
}

impl Process {
    /// Starts `bin` with `args` and `env` added to its environment in `cwd`; `files`, which the arguments name, stay
    /// until it exited. Its lines arrive on the receiver, which ends after [`Out::Exited`].
    pub fn spawn(
        bin: &Path,
        args: &[String],
        files: Files,
        env: &[(String, String)],
        cwd: &Path,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Out>)> {
        let mut command = Command::new(bin);
        command
            .args(args)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            // Where this adapter's files go: a Codync that Claude Code starts keeps its own.
            .env_remove(launch_files::DIR_ENV);
        #[cfg(unix)]
        command.env_remove(crate::shim::record::ENV);
        crate::process::own_tree(&mut command);
        let mut child = command.spawn().with_context(|| format!("starting {}", bin.display()))?;
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let stdin = child.stdin.take();
        let tree = Arc::new(Mutex::new(crate::process::Process::new(child)?));
        let (ended, leader_ended) = oneshot::channel();
        crate::process::Process::monitor(&tree, ended);
        let process =
            Arc::new(Self { stdin: Mutex::new(stdin), tree, controls: Arc::default(), next: AtomicU64::new(1) });
        let (tx, rx) = mpsc::unbounded_channel();
        let tail = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::with_capacity(STDERR_TAIL_LINES)));
        let stderr_read = {
            let tail = tail.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(target: "agent", stderr = %line);
                    push_tail(&mut tail.locked(), line);
                }
            })
        };
        let reader = process.clone();
        tokio::spawn(async move {
            let read = async {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    match serde_json::from_str::<Value>(&line) {
                        Ok(value) if value["type"] == "control_response" => reader.settle(&value["response"]).await,
                        Ok(value) => {
                            let _ = tx.send(Out::Line(value));
                        }
                        Err(_) => {
                            tracing::debug!(target: "agent", stdout = %line, "Claude Code wrote a line that isn't JSON");
                        }
                    }
                }
            };
            // Once Claude Code exited, what it wrote last is read for a moment, not until a child that kept its
            // stdout closes it (as `Acp::spawn` does, #466).
            let left = async {
                match leader_ended.await {
                    Ok(()) => tokio::time::sleep(STDERR_FLUSH).await,
                    Err(_) => std::future::pending().await,
                }
            };
            tokio::select! {
                () = read => {}
                () = left => {}
            }
            let _ = tokio::time::timeout(STDERR_FLUSH, stderr_read).await;
            let code = reader.tree.lock().await.exit_code();
            drop(files);
            reader.controls.lock().await.clear();
            let stderr = tail.locked().iter().cloned().collect::<Vec<_>>();
            let _ = tx.send(Out::Exited { code, stderr: stderr.join("\n") });
        });
        Ok((process, rx))
    }

    /// Writes one line.
    pub async fn write(&self, line: &Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(line).context("encoding a line for Claude Code")?;
        bytes.push(b'\n');
        let mut stdin = self.stdin.lock().await;
        let Some(stdin) = stdin.as_mut() else { bail!("Claude Code's input is closed") };
        stdin.write_all(&bytes).await.context("writing to Claude Code")?;
        stdin.flush().await.context("writing to Claude Code")
    }

    /// Sends a user message under `uuid`, which Claude Code echoes back (`isReplay`) once it has taken it in.
    pub async fn send_user(&self, uuid: &str, content: Value) -> Result<()> {
        self.write(&json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": content},
            "parent_tool_use_id": null}))
            .await
    }

    /// Asks Claude Code something on the control channel (`initialize`, `interrupt`, `set_model`, …) and waits for its
    /// answer.
    pub async fn control(&self, request: Value) -> Result<Value> {
        let id = format!("codync-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        self.controls.lock().await.insert(id.clone(), tx);
        let subtype = request["subtype"].as_str().unwrap_or_default().to_owned();
        self.write(&json!({"type": "control_request", "request_id": id, "request": request})).await?;
        let answer = tokio::time::timeout(CONTROL_TIMEOUT, rx).await;
        self.controls.lock().await.remove(&id);
        match answer {
            Ok(Ok(Ok(response))) => Ok(response),
            Ok(Ok(Err(error))) => Err(Refused { subtype, error }.into()),
            Ok(Err(_)) => bail!("Claude Code exited before answering {subtype}"),
            Err(_) => bail!("Claude Code didn't answer {subtype} within {}s", CONTROL_TIMEOUT.as_secs()),
        }
    }

    /// Answers a control request Claude Code sent (`can_use_tool`, `elicitation`, …).
    pub async fn answer(&self, request_id: &str, answer: std::result::Result<Value, String>) -> Result<()> {
        let response = match answer {
            Ok(response) => json!({"subtype": "success", "request_id": request_id, "response": response}),
            Err(error) => json!({"subtype": "error", "request_id": request_id, "error": error}),
        };
        self.write(&json!({"type": "control_response", "response": response})).await
    }

    async fn settle(&self, response: &Value) {
        let Some(id) = response["request_id"].as_str() else { return };
        if let Some(waiter) = self.controls.lock().await.remove(id) {
            let answer = if response["subtype"] == "success" {
                Ok(response["response"].clone())
            } else {
                Err(response["error"].as_str().unwrap_or("an error").to_owned())
            };
            let _ = waiter.send(answer);
        }
    }

    /// Closes its input so it can finish what it is writing (it may be saving a refreshed sign-in), then ends what is
    /// left of its tree.
    pub async fn stop(&self) {
        self.stdin.lock().await.take();
        let mut tree = self.tree.lock().await;
        if tree.begin_stop() {
            tree.stop_nested().await;
        }
    }
}
