//! Which processes hold an agent, on disk beside its shim's socket: the shim, what it runs, and what Codync's adapter
//! runs in a session of its own (`claude`, `codex app-server`), out of reach of whoever stops the adapter. The shim
//! ends by it what its adapter left, and the next app what a killed shim left. A process is told by its pid and when it
//! started, so one that took the pid later is never touched.
//!
//! Each agent leads a session, which is what is ended: its MCP servers and commands may outlive it. The system gives a
//! session's id to no new process while anything is left in it, so one an agent led stays the agent's until it is
//! empty. Once its leader is gone and it was empty, the id may have gone to another: such a session is taken for the
//! agent's only if something in it started right after the agent did ([`AT_START`]), since the same start of the system,
//! and unless the adapter noted that it had ended it.

use super::{Left, RECORD};
use crate::process::{
    JobProcess, NESTED_GRACE, POLL, boot, end_session, end_tree, list_processes, retain_running, sessions_in, started,
    starts_in, starts_within,
};
use anyhow::Result;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::time::Instant;

/// What starts in an agent's session this soon after it (its MCP servers) is the agent's: pids are given in turn, so the
/// agent's own comes round again only after every other one (99,999 on macOS, 32,768 or more on Linux).
const AT_START: Duration = Duration::from_secs(10);
/// How long what had its moment is killed for, before it is given up on.
const KILLING: Duration = Duration::from_secs(15);
/// How long the processes are listed again for when that fails, as it may on a computer too busy to run `ps`.
const LOOKING: Duration = Duration::from_secs(15);
/// The longest [`end_agents`] takes.
pub(super) const ENDING: Duration = Duration::from_secs(LOOKING.as_secs() + NESTED_GRACE.as_secs() + KILLING.as_secs());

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
    /// The start of the system it ran in ([`boot`]); `None` when that couldn't be told.
    boot: Option<String>,
}

/// Begins the line that says the agent with the pid after it was ended, with its session.
const ENDED: &str = "ended ";

impl Noted {
    /// A line `note` wrote; `None` for one cut short.
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split(' ');
        let name = fields.next()?;
        let role = [Role::Shim, Role::Agent].into_iter().find(|role| role.name() == name)?;
        let pid = fields.next()?.parse().ok()?;
        let start = fields.next().filter(|start| !start.is_empty())?.to_owned();
        let boot = fields.next().filter(|boot| !boot.is_empty()).map(str::to_owned);
        Some(Self { role, pid, start, boot })
    }

    fn runs(&self) -> bool {
        started(self.pid).as_ref() == Some(&self.start)
    }

    /// Whether the session it led is still its own, if anything `listed` is left in it; `None` when only that would tell
    /// and the processes couldn't be listed.
    fn owns_session(&self, listed: Option<&[JobProcess]>) -> Option<bool> {
        if let Some(start) = started(self.pid) {
            return Some(start == self.start);
        }
        if self.boot.is_none() || self.boot != boot() {
            return Some(false);
        }
        let starts = starts_in(self.pid, listed?);
        Some(starts.iter().any(|start| starts_within(AT_START, &self.start, start)))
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
    append(record, &format!("{} {pid} {start} {}\n", role.name(), boot().unwrap_or_default()));
}

/// Notes that this process ended `pid`, an agent it started, with its session ([`keep_own`]).
pub(crate) fn ended_own(pid: u32) {
    if let Some(record) = OWN.get() {
        append(record, &format!("{ENDED}{pid}\n"));
    }
}

fn append(record: &Path, line: &str) {
    let written = std::fs::File::options()
        .create(true)
        .append(true)
        .open(record)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    if let Err(error) = written {
        tracing::warn!(error = format!("{error:#}"), "couldn't note an agent's process");
    }
}

/// What `record` names as `role`, without what was noted as ended since.
fn noted(record: &Path, role: Role) -> Vec<Noted> {
    let mut found: Vec<Noted> = Vec::new();
    for line in std::fs::read_to_string(record).unwrap_or_default().lines() {
        if let Some(ended) = line.strip_prefix(ENDED) {
            found.retain(|noted| ended.parse() != Ok(noted.pid));
        } else if let Some(noted) = Noted::parse(line).filter(|noted| noted.role == role && !found.contains(noted)) {
            found.push(noted);
        }
    }
    found
}

/// Waits until nothing is left in any of `sessions`, or `within` ran out; keeps those with something left.
async fn gone(sessions: &mut Vec<u32>, within: Duration) {
    let deadline = Instant::now() + within;
    retain_running(sessions).await;
    while !sessions.is_empty() && Instant::now() < deadline {
        tokio::time::sleep(POLL).await;
        retain_running(sessions).await;
    }
}

/// Ends what `record` names for an app whose agent must be gone: its shim gets `grace` to finish stopping it, then
/// whatever is left is ended here.
pub(super) async fn end(record: &Path, grace: Duration) -> Left {
    let deadline = Instant::now() + grace;
    for shim in noted(record, Role::Shim) {
        while shim.runs() && Instant::now() < deadline {
            tokio::time::sleep(POLL).await;
        }
        // A shim this very process runs (a test's) isn't one to kill.
        if shim.runs() && shim.pid != std::process::id() {
            end_tree(shim.pid, &shim.start).await;
        }
    }
    end_agents(record).await
}

/// What `list` lists, tried again while it fails, for at most `looking`.
async fn listed<L: Future<Output = Result<Vec<JobProcess>>>>(
    looking: Duration,
    list: impl Fn() -> L,
) -> Option<Vec<JobProcess>> {
    let deadline = Instant::now() + looking;
    loop {
        match list().await {
            Ok(listed) => return Some(listed),
            Err(_) if Instant::now() < deadline => tokio::time::sleep(POLL).await,
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't list what is left of an agent");
                return None;
            }
        }
    }
}

/// Ends the agents `record` names, each with everything in its session and under it, and waits until they are gone; the
/// record goes with them, and stays while that can't be told. Their input closed with whoever ran them, so each gets a moment to exit by itself first
/// (Claude Code may be saving a refreshed sign-in).
pub(crate) async fn end_agents(record: &Path) -> Left {
    end_listed(record, LOOKING, list_processes).await
}

/// [`end_agents`], with the processes as `list` lists them, tried for `looking`.
async fn end_listed<L: Future<Output = Result<Vec<JobProcess>>>>(
    record: &Path,
    looking: Duration,
    list: impl Fn() -> L,
) -> Left {
    let agents = noted(record, Role::Agent);
    let listed = if agents.is_empty() { None } else { listed(looking, list).await };
    let (mut left, mut unknown) = (Vec::new(), 0);
    for agent in agents {
        match agent.owns_session(listed.as_deref()) {
            Some(true) => left.push(agent.pid),
            Some(false) => {}
            None => unknown += 1,
        }
    }
    gone(&mut left, Duration::ZERO).await;
    let found = left.len();
    // The commands they run in sessions of their own, which nothing leads to once an agent exits.
    for agent in left.clone() {
        let under = sessions_in(listed.as_deref().unwrap_or_default(), agent);
        left.extend(under.into_iter().filter_map(|sid| u32::try_from(sid).ok()));
    }
    left.sort_unstable();
    left.dedup();
    gone(&mut left, NESTED_GRACE).await;
    let deadline = Instant::now() + KILLING;
    while !left.is_empty() && Instant::now() < deadline {
        for session in &left {
            end_session(*session).await;
        }
        gone(&mut left, Duration::from_secs(1)).await;
    }
    if !left.is_empty() {
        tracing::warn!(pids = ?left, "couldn't end an agent's processes");
    } else if unknown == 0 {
        let _ = std::fs::remove_file(record);
    }
    Left { found: found + unknown, running: left.len().min(found) + unknown }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_cut_short_or_a_pid_another_process_took_names_nothing() {
        let me = std::process::id();
        let start = started(me).expect("this process runs");
        let noted = |start: &str| Noted::parse(&format!("agent {me} {start}")).expect("a whole line");
        assert!(noted(&start).runs() && noted(&start).owns_session(None) == Some(true));
        let later = noted(&format!("{start}0"));
        assert!(!later.runs() && later.owns_session(None) == Some(false), "another process's start");
        for line in ["", "agent", "agent 12", "agent 12 ", "agent x 1", "other 12 1"] {
            assert_eq!(Noted::parse(line), None, "{line:?}");
        }
    }

    /// An agent that runs for `secs`: it leads a session of its own and leaves a server there and a command in another
    /// one, whose pids it returns.
    async fn leaves_two(record: &Path, secs: &str) -> (tokio::process::Child, [u32; 2]) {
        use tokio::io::{AsyncBufReadExt as _, BufReader};
        let script = r#"use POSIX "setsid"; $| = 1; my ($secs) = @ARGV;
            for my $apart (0, 1) { if (!fork) { setsid if $apart; print "$apart $$\n"; close STDOUT; sleep 60; exit } }
            close STDOUT; sleep $secs"#;
        let mut command = tokio::process::Command::new("perl");
        command.args(["-e", script, secs]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped());
        crate::process::own_tree(&mut command);
        let mut leader = command.spawn().expect("perl runs");
        note(record, Role::Agent, leader.id().expect("running"));
        let mut lines = BufReader::new(leader.stdout.take().expect("piped")).lines();
        let mut left = [0; 2];
        for _ in 0..left.len() {
            let line = lines.next_line().await.expect("a line").expect("a pid");
            let (apart, pid) = line.split_once(' ').expect("which of the two");
            left[usize::from(apart == "1")] = pid.parse().expect("a number");
        }
        (leader, left)
    }

    fn new_record() -> PathBuf {
        std::env::temp_dir().join(format!("codync-record-{}.{RECORD}", uuid::Uuid::new_v4()))
    }

    #[tokio::test]
    async fn what_an_agent_leaves_as_it_exits_in_its_grace_ends_too() {
        let record = new_record();
        let (_leader, left) = leaves_two(&record, "1").await;
        assert_eq!(end_agents(&record).await.running, 0);
        assert_eq!(left.map(|pid| started(pid).is_some()), [false; 2], "its server and its command");
        assert!(!record.exists());
    }

    #[tokio::test]
    async fn what_an_agent_left_before_the_cleanup_ends_too() {
        let record = new_record();
        let (mut leader, [server, command]) = leaves_two(&record, "0").await;
        leader.wait().await.expect("it exits");
        assert_eq!(end_agents(&record).await, Left { found: 1, running: 0 });
        assert_eq!(started(server), None, "the server in its session");
        assert!(!record.exists());
        end_tree(command, &started(command).expect("no one's any more")).await;
    }

    /// `ps` can fail on a computer too busy to run it: what is left is looked for again, and stays named till it's found.
    #[tokio::test]
    async fn an_agent_that_cant_be_looked_for_keeps_its_record() {
        let record = new_record();
        let (mut leader, [server, command]) = leaves_two(&record, "0").await;
        leader.wait().await.expect("it exits");
        let fails = || async { anyhow::bail!("ps failed") };
        assert_eq!(end_listed(&record, Duration::ZERO, fails).await, Left { found: 1, running: 1 });
        assert!(record.exists() && started(server).is_some());

        let tries = std::cell::Cell::new(0);
        let fails_once = || async {
            tries.set(tries.get() + 1);
            anyhow::ensure!(tries.get() > 1, "ps failed");
            list_processes().await
        };
        assert_eq!(end_listed(&record, LOOKING, fails_once).await, Left { found: 1, running: 0 });
        assert!(!record.exists() && started(server).is_none());
        end_tree(command, &started(command).expect("no one's any more")).await;
    }

    /// Noted as ended, before a restart of the system, or long before anything in the session started.
    #[tokio::test]
    async fn a_session_without_its_leader_that_may_be_anothers_by_now_is_left_alone() {
        let record = new_record();
        let (mut leader, [server, command]) = leaves_two(&record, "0").await;
        leader.wait().await.expect("it exits");
        let line = std::fs::read_to_string(&record).expect("noted");
        let boot = boot().expect("this system tells its starts apart");
        let pid = line.split(' ').nth(1).expect("its pid");
        // An agent that led it long before what is in it started: the pid came round again.
        let start = line.split(' ').nth(2).expect("its start");
        let reused = line.replace(start, "0");
        let ended = format!("{line}{ENDED}{pid}\n");
        for other in [line.replace(&boot, "another"), line.replace(&boot, ""), ended, reused] {
            std::fs::write(&record, other).expect("a record");
            assert_eq!(end_agents(&record).await, Left::default());
            assert!(started(server).is_some(), "another's by now");
        }
        std::fs::write(&record, line).expect("a record");
        assert_eq!(end_agents(&record).await.found, 1);
        end_tree(command, &started(command).expect("no one's any more")).await;
    }

    /// An adapter notes each agent it starts, and takes it back once it stopped it, however that went.
    #[tokio::test]
    async fn an_agent_its_adapter_ended_is_noted_as_ended() {
        let record = OWN.get_or_init(new_record);
        for script in ["exit", "sleep 60"] {
            let mut command = tokio::process::Command::new("perl");
            command.args(["-e", script]).stdin(std::process::Stdio::null());
            crate::process::own_tree(&mut command);
            let child = command.spawn().expect("perl runs");
            let pid = child.id().expect("running");
            let mut process = crate::process::Process::new(child).expect("owns its tree");
            let named = || noted(record, Role::Agent).iter().any(|agent| agent.pid == pid);
            assert!(named(), "{script}");
            process.stop_within(Duration::from_secs(1)).await;
            assert!(!named(), "{script}");
        }
    }
}
