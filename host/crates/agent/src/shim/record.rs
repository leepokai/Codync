//! Which processes hold an agent, on disk beside its shim's socket: the shim, what it runs, and what Codync's adapter
//! runs in a session of its own (`claude`, `codex app-server`), out of reach of whoever stops the adapter. The shim
//! ends by it what its adapter left, and the next app what a killed shim left. A process is told by its pid and when it
//! started, so one that took the pid later is never touched.

use super::{Left, RECORD};
use crate::process::{NESTED_GRACE, POLL, end_tree, started};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::time::Instant;

/// How long what had its moment is killed for, before it is given up on.
const KILLING: Duration = Duration::from_secs(15);
/// The longest [`end_agents`] takes.
pub(super) const ENDING: Duration = Duration::from_secs(NESTED_GRACE.as_secs() + KILLING.as_secs());

/// Names the record to the adapter a shim runs. It goes no further: what the adapter runs may be a Codync of its own.
pub(crate) const ENV: &str = "CODYNC_AGENT_RECORD";

/// The record this process notes the agents it runs in: an adapter's.
static OWN: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Shim,
    Agent,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Shim => "shim",
            Self::Agent => "agent",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Noted {
    role: Role,
    pid: u32,
    start: String,
}

impl Noted {
    /// A line `note` wrote; `None` for one cut short.
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split(' ');
        let name = fields.next()?;
        let role = [Role::Shim, Role::Agent].into_iter().find(|role| role.name() == name)?;
        let pid = fields.next()?.parse().ok()?;
        let start = fields.next().filter(|start| !start.is_empty())?.to_owned();
        Some(Self { role, pid, start })
    }

    fn runs(&self) -> bool {
        started(self.pid).as_ref() == Some(&self.start)
    }
}

/// The record of the agent behind `socket`.
pub(crate) fn path(socket: &Path) -> PathBuf {
    socket.with_extension(RECORD)
}

/// Notes from now on every agent this process starts in the record its shim named, if one did.
pub(crate) fn keep_own() {
    if let Some(record) = std::env::var_os(ENV) {
        let _ = OWN.set(record.into());
    }
}

/// Notes `pid`, an agent this process started ([`keep_own`]).
pub(crate) fn note_own(pid: u32) {
    if let Some(record) = OWN.get() {
        note(record, Role::Agent, pid);
    }
}

pub(crate) fn note(record: &Path, role: Role, pid: u32) {
    // One that ended already has nothing to stop.
    let Some(start) = started(pid) else { return };
    let line = format!("{} {pid} {start}\n", role.name());
    let written = std::fs::File::options()
        .create(true)
        .append(true)
        .open(record)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    if let Err(error) = written {
        tracing::warn!(error = format!("{error:#}"), "couldn't note an agent's process");
    }
}

fn running(record: &Path, role: Role) -> Vec<Noted> {
    let noted = std::fs::read_to_string(record).unwrap_or_default();
    let mut found: Vec<Noted> = Vec::new();
    for noted in noted.lines().filter_map(Noted::parse).filter(|noted| noted.role == role && noted.runs()) {
        if !found.contains(&noted) {
            found.push(noted);
        }
    }
    found
}

/// Waits until none of `left` runs, or `within` ran out.
async fn gone(left: &mut Vec<Noted>, within: Duration) {
    let deadline = Instant::now() + within;
    left.retain(Noted::runs);
    while !left.is_empty() && Instant::now() < deadline {
        tokio::time::sleep(POLL).await;
        left.retain(Noted::runs);
    }
}

/// Ends what `record` names for an app whose agent must be gone: its shim gets `grace` to finish stopping it, then
/// whatever is left is ended here.
pub(super) async fn end(record: &Path, grace: Duration) -> Left {
    let mut shim = running(record, Role::Shim);
    gone(&mut shim, grace).await;
    // A shim this very process runs (a test's) isn't one to kill.
    for stuck in shim.iter().filter(|shim| shim.pid != std::process::id()) {
        end_tree(stuck.pid, &stuck.start).await;
    }
    end_agents(record).await
}

/// Ends the agents `record` names, each with everything under it, and waits until they are gone; the record goes with
/// them. Their input closed with whoever ran them, so each gets a moment to exit by itself first (Claude Code may be
/// saving a refreshed sign-in).
pub(crate) async fn end_agents(record: &Path) -> Left {
    let mut left = running(record, Role::Agent);
    let found = left.len();
    gone(&mut left, NESTED_GRACE).await;
    let deadline = Instant::now() + KILLING;
    while !left.is_empty() && Instant::now() < deadline {
        for agent in &left {
            end_tree(agent.pid, &agent.start).await;
        }
        gone(&mut left, Duration::from_secs(1)).await;
    }
    if left.is_empty() {
        let _ = std::fs::remove_file(record);
    } else {
        tracing::warn!(pids = ?left.iter().map(|agent| agent.pid).collect::<Vec<_>>(), "couldn't end an agent's processes");
    }
    Left { found, running: left.len() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_cut_short_or_a_pid_another_process_took_names_nothing() {
        let me = std::process::id();
        let start = started(me).expect("this process runs");
        let noted = Noted::parse(&format!("agent {me} {start}")).expect("a whole line");
        assert!(noted.runs());
        assert!(!Noted { start: format!("{start}0"), ..noted }.runs(), "another process's start");
        for line in ["", "agent", "agent 12", "agent 12 ", "agent x 1", "other 12 1"] {
            assert_eq!(Noted::parse(line), None, "{line:?}");
        }
    }
}
