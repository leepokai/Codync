//! Commands another computer's bot runs here (`bash`): each one a job from the start, in the host's own process tree,
//! sandboxed where this computer can hold it unless the user turned the grant's sandbox off
//! ([commands](../../../docs/features/remote-computers.md#the-remote-tools)). A
//! command still running when its call stops waiting (its timeout, a lost connection) goes on as a background job
//! the bot reads with `job`; a cancel stops it. Jobs end with the grant that let them run, after a day nobody read
//! them, or with the host.

use super::grants::{Grant, Sandbox};
use super::paths::{self, Private};
use crate::LockExt;
use crate::hub::Hub;
use anyhow::{Context, Result, anyhow};
use codync_agent::process::{self, Process};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::watch;

/// How long a command is waited for by default, and at most.
const WAIT: Duration = Duration::from_mins(2);
const WAIT_MAX: Duration = Duration::from_mins(10);
/// The output a job keeps: its last MiB.
const KEPT: usize = 1024 * 1024;
/// What a result shows of new output: its first and last characters.
const SHOWN: usize = 15_000;
/// A job nobody read for this long is stopped; an ended one is forgotten sooner.
const IDLE: Duration = Duration::from_hours(24);
const ENDED_KEPT: Duration = Duration::from_hours(1);
/// How long a command asked to stop has before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// How long after its caller went away a call waits to hear whether that was a cancel.
const CANCEL_HEARD: Duration = Duration::from_secs(2);
const EXIT_POLL: Duration = Duration::from_millis(200);

/// How a job is: `None` running, `Some(code)` ended (with no code when a signal ended it).
type Exit = Option<Ended>;

/// A job's end, with its exit code when it had one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended(pub Option<i32>);

/// Every job on this computer, by id (the call id that started it).
static JOBS: LazyLock<Mutex<HashMap<String, Arc<Job>>>> = LazyLock::new(Mutex::default);

/// How a job runs, fixed when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isolation {
    Sandboxed,
    /// This computer can't run the sandbox: commands run as they are.
    Unavailable,
    /// The user turned its grant's sandbox off: it stops once it is back on.
    Off,
}

/// Who a job is for: one bot of one computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub computer_id: String,
    pub bot: String,
}

pub struct Job {
    pub id: String,
    pub owner: Owner,
    pub command: String,
    pub cwd: PathBuf,
    /// The folders its sandbox lets it change, fixed at launch: it stops when the grant no longer holds one.
    scope: Vec<PathBuf>,
    pub started: i64,
    pub isolation: Isolation,
    output: Mutex<Output>,
    process: tokio::sync::Mutex<Process>,
    /// `Some(exit code)` once it ended.
    ended: watch::Receiver<Exit>,
    stop: watch::Sender<bool>,
    read_at: Mutex<Instant>,
}

/// What a job wrote (stdout and stderr together), its last [`KEPT`] bytes, and how far its owner read.
#[derive(Default)]
struct Output {
    kept: VecDeque<u8>,
    total: u64,
    seen: u64,
}

impl Output {
    fn push(&mut self, bytes: &[u8]) {
        self.kept.extend(bytes);
        self.total += bytes.len() as u64;
        let over = self.kept.len().saturating_sub(KEPT);
        self.kept.drain(..over);
    }

    /// What was written since the last read, and how many bytes of it were no longer kept.
    fn take_new(&mut self) -> (String, u64) {
        let first_kept = self.total - self.kept.len() as u64;
        let from = self.seen.max(first_kept);
        let lost = from - self.seen;
        let skip = usize::try_from(from - first_kept).unwrap_or(usize::MAX);
        let bytes: Vec<u8> = self.kept.iter().skip(skip).copied().collect();
        self.seen = self.total;
        (String::from_utf8_lossy(&bytes).into_owned(), lost)
    }
}

/// `text`'s first and last [`SHOWN`] characters, saying what was left out between them.
fn clip(text: &str, lost: u64) -> String {
    let count = text.chars().count();
    let mut out = if lost > 0 { format!("[{lost} earlier bytes are no longer kept]\n") } else { String::new() };
    if count <= SHOWN * 2 {
        out.push_str(text);
    } else {
        let head: String = text.chars().take(SHOWN).collect();
        let tail: String = text.chars().skip(count - SHOWN).collect();
        let _ = write!(out, "{head}\n[… {} characters left out …]\n{tail}", count - SHOWN * 2);
    }
    out
}

impl Job {
    fn exit(&self) -> Exit {
        *self.ended.borrow()
    }

    /// Its new output and state, for its owner.
    fn read(&self) -> Value {
        *self.read_at.locked() = Instant::now();
        let (text, lost) = self.output.locked().take_new();
        let mut state = json!({"job": self.id, "output": clip(&text, lost)});
        match self.exit() {
            Some(Ended(code)) => state["exitCode"] = json!(code),
            None => state["running"] = true.into(),
        }
        state
    }

    async fn stop(&self) {
        self.stop.send_replace(true);
        let _ = tokio::time::timeout(STOP_GRACE * 2, until_ended(self.ended.clone())).await;
    }

    fn listed(&self) -> Value {
        json!({"job": self.id, "command": self.command, "cwd": self.cwd, "started": self.started,
            "running": self.exit().is_none(), "sandboxed": self.sandboxed()})
    }

    fn sandboxed(&self) -> bool {
        self.isolation == Isolation::Sandboxed
    }
}

/// Resolves once a job ended (or its supervisor is gone).
async fn until_ended(mut ended: watch::Receiver<Exit>) {
    let _ = ended.wait_for(Option::is_some).await.is_ok();
}

/// How a `bash` call ended here.
pub enum Ran {
    /// Its answer.
    Answered(Value),
    /// The caller went away; a cancel stopped the command, else it goes on as a job.
    Gone,
}

/// `bash {command, cwd, timeout?, background?}` for `owner`, as call `id`. `gone` resolves when the caller goes
/// away, to whether it cancelled the call ([`caller_gone`]).
pub async fn bash(
    grant: &Grant,
    owner: Owner,
    id: &str,
    args: &Value,
    gone: impl Future<Output = bool>,
) -> Result<Ran, super::files::OpError> {
    let command = args["command"].as_str().filter(|c| !c.trim().is_empty()).context("`command` is required")?;
    let cwd = args["cwd"].as_str().context("`cwd` is required: a folder granted on this computer")?;
    let at = paths::inside(grant, &Private::here(), paths::plain(cwd)?)?;
    if !at.path.is_dir() {
        return Err(anyhow!("{} isn't a folder", at.path.display()).into());
    }
    let job = start(owner, id, command, at.path, grant)?;
    let shown = |mut state: Value| {
        state["cwd"] = json!(job.cwd);
        state["sandboxed"] = job.sandboxed().into();
        state
    };
    if args["background"] == true {
        return Ok(Ran::Answered(shown(json!({"job": job.id, "running": true}))));
    }
    let wait = args["timeout"].as_u64().map_or(WAIT, |s| Duration::from_secs(s).min(WAIT_MAX));
    tokio::select! {
        () = until_ended(job.ended.clone()) => {
            let state = job.read();
            forget(&job.id);
            Ok(Ran::Answered(shown(state)))
        }
        () = tokio::time::sleep(wait) => {
            let mut state = job.read();
            state["note"] = format!("still running after {} s: it goes on as job {}; read or stop it with remote_job",
                wait.as_secs(), job.id).into();
            Ok(Ran::Answered(shown(state)))
        }
        cancel = gone => {
            if cancel {
                job.stop().await;
                forget(&job.id);
            }
            Ok(Ran::Gone)
        }
    }
}

/// Resolves when `call`'s caller goes away, to whether it cancelled the call: the cancel comes a moment after it
/// stopped reading.
pub async fn caller_gone(call: &codync_network::IncomingCall) -> bool {
    call.cancelled().await;
    let until = Instant::now() + CANCEL_HEARD;
    while Instant::now() < until {
        if call.cancel_asked() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    call.cancel_asked()
}

/// Starts `command` in `cwd` as job `id`, sandboxed to `grant`'s folders where this computer can hold it and the grant
/// keeps the sandbox on.
fn start(owner: Owner, id: &str, command: &str, cwd: PathBuf, grant: &Grant) -> Result<Arc<Job>> {
    if JOBS.locked().contains_key(id) {
        anyhow::bail!("job {id} already runs");
    }
    let folders: Vec<PathBuf> = grant.folders.iter().map(PathBuf::from).collect();
    let Launch { line, env, isolation } = launch(command, &folders, grant.sandbox)?;
    let mut shell = codync_agent::shell::line(&line);
    shell.env.extend(env);
    let mut cmd = shell.tokio();
    cmd.current_dir(&cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    process::own_tree(&mut cmd);
    let mut child = cmd.spawn().with_context(|| format!("starting `{command}`"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (stop, stop_seen) = watch::channel(false);
    let (ended_tx, ended) = watch::channel(None);
    let job = Arc::new(Job {
        id: id.to_owned(),
        owner,
        command: command.to_owned(),
        cwd,
        scope: folders,
        started: crate::store::now_ms(),
        isolation,
        output: Mutex::default(),
        process: tokio::sync::Mutex::new(Process::new(child)?),
        ended,
        stop,
        read_at: Mutex::new(Instant::now()),
    });
    {
        let mut jobs = JOBS.locked();
        // A grant change after `grant` was read: its recheck may already have looked, so this job doesn't start.
        if super::grants::generation(&job.owner.computer_id) != grant.generation {
            drop(jobs);
            tokio::spawn(async move { job.stop().await });
            anyhow::bail!("the grant here changed while `{command}` was starting: run it again");
        }
        jobs.insert(id.to_owned(), job.clone());
    }
    let mut readers = Vec::new();
    readers.extend(stdout.map(|o| tokio::spawn(capture(job.clone(), o))));
    readers.extend(stderr.map(|e| tokio::spawn(capture(job.clone(), e))));
    tokio::spawn(supervise(job.clone(), stop_seen, ended_tx, readers));
    reap_now_and_then();
    Ok(job)
}

/// How a command starts: its shell line, its launch environment, how it is isolated.
struct Launch {
    line: String,
    env: Vec<(String, String)>,
    isolation: Isolation,
}

/// How a command of a grant whose sandbox is `sandbox` runs here.
pub fn isolation(sandbox: Sandbox) -> Isolation {
    match sandbox {
        Sandbox::Off => Isolation::Off,
        Sandbox::On if crate::sandbox::support().is_usable() => Isolation::Sandboxed,
        Sandbox::On => Isolation::Unavailable,
    }
}

/// The shell line that runs `command` under the remote shell's sandbox ([`crate::sandbox::remote_shell`]) and its
/// launch environment: the command as it is where this computer has no sandbox or the grant turned it off.
fn launch(command: &str, folders: &[PathBuf], sandbox: Sandbox) -> Result<Launch> {
    let isolation = isolation(sandbox);
    if isolation != Isolation::Sandboxed {
        return Ok(Launch { line: command.to_owned(), env: Vec::new(), isolation });
    }
    let inner =
        if cfg!(windows) { command.to_owned() } else { format!("/bin/sh -c {}", codync_agent::shell::quote(command)) };
    let mut env = Vec::new();
    let exe = std::env::current_exe()?;
    let line = crate::sandbox::wrap_command(&exe, &inner, &crate::sandbox::remote_shell(folders), &mut env)?;
    Ok(Launch { line, env, isolation })
}

async fn capture(job: Arc<Job>, mut from: impl AsyncRead + Unpin) {
    let mut buf = vec![0; 16 * 1024];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0 {
            break;
        }
        job.output.locked().push(&buf[..n]);
    }
}

async fn supervise(
    job: Arc<Job>,
    mut stop: watch::Receiver<bool>,
    ended: watch::Sender<Exit>,
    readers: Vec<tokio::task::JoinHandle<()>>,
) {
    let asked = loop {
        tokio::select! {
            // Only ever set to true; a dropped sender asks too.
            _ = stop.changed() => break true,
            () = tokio::time::sleep(EXIT_POLL) => {
                if job.process.lock().await.exited().unwrap_or(true) {
                    break false;
                }
            }
        }
    };
    let code = {
        let mut process = job.process.lock().await;
        if asked {
            process.stop_gracefully(STOP_GRACE).await;
        } else {
            process.kill().await;
        }
        process.exit_code()
    };
    // What it wrote last, before its end is told.
    for reader in readers {
        let _ = tokio::time::timeout(Duration::from_secs(2), reader).await;
    }
    ended.send_replace(Some(Ended(code)));
}

fn forget(id: &str) {
    JOBS.locked().remove(id);
}

fn owned(id: &str, owner: &Owner) -> Result<Arc<Job>> {
    JOBS.locked()
        .get(id)
        .filter(|job| &job.owner == owner)
        .cloned()
        .with_context(|| format!("no job {id} of yours here (it ended and was read, or this computer restarted)"))
}

/// `job {id, action: output|stop}`: a job's new output, or stops it.
pub async fn job(owner: &Owner, args: &Value) -> Result<Value> {
    let id = args["id"].as_str().context("`id` is required")?;
    let job = owned(id, owner)?;
    match args["action"].as_str().unwrap_or("output") {
        "output" => {}
        "stop" => job.stop().await,
        other => anyhow::bail!("`action` is output or stop, not {other}"),
    }
    let state = job.read();
    if job.exit().is_some() {
        forget(id);
    }
    Ok(state)
}

/// `jobs {}`: the calling bot's jobs here.
pub fn jobs(owner: &Owner) -> Value {
    let list: Vec<Value> = JOBS.locked().values().filter(|j| &j.owner == owner).map(|j| j.listed()).collect();
    json!({"jobs": list})
}

/// Stops `computer_id`'s jobs whose grant no longer lets them run: it went, lost shell, no longer holds a folder
/// the job's sandbox was started with (its own folder among them), or has its sandbox back on while the job runs
/// without one by the user's choice.
pub fn recheck(hub: &Hub, computer_id: &str) {
    let allowed = |j: &Job| {
        super::grant_of(hub, &j.owner).is_some_and(|g| {
            let holds = |p: &std::path::Path| g.folders.iter().any(|f| p.starts_with(f));
            let bare_allowed = j.isolation != Isolation::Off || g.sandbox == Sandbox::Off;
            g.shell && bare_allowed && holds(&j.cwd) && j.scope.iter().all(|p| holds(p))
        })
    };
    let lost: Vec<Arc<Job>> =
        JOBS.locked().values().filter(|j| j.owner.computer_id == computer_id && !allowed(j)).cloned().collect();
    for job in lost {
        tracing::info!(job = job.id, "a remote job's grant went: stopping it");
        forget(&job.id);
        tokio::spawn(async move { job.stop().await });
    }
}

/// Starts the sweep that stops jobs nobody read for a day and forgets ended ones, once.
fn reap_now_and_then() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        tokio::spawn(async {
            loop {
                tokio::time::sleep(Duration::from_mins(10)).await;
                reap(IDLE, ENDED_KEPT).await;
            }
        });
    });
}

async fn reap(idle: Duration, ended_kept: Duration) {
    let gone: Vec<Arc<Job>> = {
        let mut jobs = JOBS.locked();
        let old = |j: &Job| {
            let quiet = j.read_at.locked().elapsed();
            quiet > idle || (j.exit().is_some() && quiet > ended_kept)
        };
        let ids: Vec<String> = jobs.values().filter(|j| old(j)).map(|j| j.id.clone()).collect();
        ids.iter().filter_map(|id| jobs.remove(id)).collect()
    };
    for job in gone {
        job.stop().await;
    }
}

#[cfg(test)]
mod tests;
