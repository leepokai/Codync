//! A program's tree on Unix: the session it leads (`own_tree`) with every process group in it, and what `ps` lists.

use super::process::{JobProcess, descendants, parse_ps};
use anyhow::{Context, Result};
use std::time::Duration;
use tokio::process::Child;

/// Lists every process on this computer, for [`listed`].
fn ps() -> std::process::Command {
    let mut ps = std::process::Command::new("ps");
    ps.args(["-A", "-o", "pid=,ppid=,comm="]);
    ps
}

/// Every process on this computer.
pub async fn list_processes() -> Result<Vec<JobProcess>> {
    listed(&tokio::process::Command::from(ps()).output().await?)
}

fn listed(output: &std::process::Output) -> Result<Vec<JobProcess>> {
    anyhow::ensure!(output.status.success(), "ps failed");
    Ok(parse_ps(&String::from_utf8_lossy(&output.stdout)))
}

/// `pid`'s session, or `None` once it's gone (a zombie's too, on macOS).
pub fn session(pid: u32) -> Option<libc::pid_t> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    // SAFETY: getsid only reads the process table.
    let sid = unsafe { libc::getsid(pid) };
    (sid >= 0).then_some(sid)
}

/// When `pid` started, as this system counts it: what tells it from a later process with the same pid. `None` once it
/// ended, a zombie included.
#[cfg(target_os = "linux")]
pub fn started(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name, in parentheses, may hold spaces and parentheses; the state and the 19 fields to the start follow it.
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    let ended = matches!(fields.next()?, "Z" | "X");
    fields.nth(18).filter(|_| !ended).map(str::to_owned)
}

/// When `pid` started: what tells it from a later process with the same pid. `None` once it ended, a zombie included.
#[cfg(target_os = "macos")]
pub fn started(pid: u32) -> Option<String> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: zero is a valid proc_bsdinfo value; proc_pidinfo writes at most `size` bytes, into this object.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    let runs = read == size && info.pbi_status != libc::SZOMB;
    runs.then(|| format!("{}.{:06}", info.pbi_start_tvsec, info.pbi_start_tvusec))
}

/// What tells this start of the system (of the container, on Linux) from any other: pids begin anew with each.
#[cfg(target_os = "linux")]
pub(crate) fn boot() -> Option<String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("{}.{}", id.trim(), started(1)?))
}

/// What tells this start of the system from any other: pids begin anew with each.
#[cfg(target_os = "macos")]
pub(crate) fn boot() -> Option<String> {
    let mut id = [0_u8; 64];
    let mut size = id.len();
    let name = c"kern.bootsessionuuid".as_ptr();
    // SAFETY: the name is a C string; sysctlbyname writes at most `size` bytes, into this buffer.
    let read = unsafe { libc::sysctlbyname(name, id.as_mut_ptr().cast(), &raw mut size, std::ptr::null_mut(), 0) };
    let id = std::ffi::CStr::from_bytes_until_nul(&id).ok().filter(|_| read == 0)?;
    id.to_str().ok().filter(|id| !id.is_empty()).map(str::to_owned)
}

/// Ends the program `pid` leads (`own_tree`), with everything under it, whatever session it runs in; nothing when it
/// isn't the process that started at `start` any more, or leads no session: the one it runs in would be another's.
pub(crate) async fn end_tree(pid: u32, start: &str) {
    let listed = listed_or(pid).await;
    let own = session(pid).filter(|sid| u32::try_from(*sid) == Ok(pid));
    if started(pid).as_deref() != Some(start) || own.is_none() {
        return;
    }
    for sid in sessions_in(&listed, pid).into_iter().chain(own) {
        end_groups(sid, &listed);
    }
}

/// Ends session `leader`, whether its leader still runs or not, with the sessions under a leader that does.
pub(crate) async fn end_session(leader: u32) {
    let Ok(own) = libc::pid_t::try_from(leader) else { return };
    let listed = listed_or(leader).await;
    for sid in sessions_in(&listed, leader).into_iter().chain([own]) {
        end_groups(sid, &listed);
    }
}

/// Every process on this computer, or `pid` alone when they can't be listed.
async fn listed_or(pid: u32) -> Vec<JobProcess> {
    list_processes().await.unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't list a program's processes");
        vec![JobProcess { pid, parent: 0, name: String::new() }]
    })
}

/// Keeps those of `sessions` with a process left in them, zombies aside; all of them while that can't be told.
pub(crate) async fn retain_running(sessions: &mut Vec<u32>) {
    let runs_in =
        |sid: u32, pid: u32| libc::pid_t::try_from(sid).is_ok_and(|sid| in_session(sid, pid)) && started(pid).is_some();
    // Listing every process is for those whose leader is gone.
    if sessions.iter().all(|sid| runs_in(*sid, *sid)) {
        return;
    }
    match list_processes().await {
        Ok(listed) => sessions.retain(|sid| listed.iter().any(|process| runs_in(*sid, process.pid))),
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't list a program's processes"),
    }
}

/// When each process in session `sid` started ([`started`]); none while they can't be listed.
pub(crate) async fn starts_in(sid: u32) -> Vec<String> {
    let Ok(sid) = libc::pid_t::try_from(sid) else { return Vec::new() };
    match list_processes().await {
        Ok(listed) => listed.iter().filter(|p| in_session(sid, p.pid)).filter_map(|p| started(p.pid)).collect(),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't list a program's processes");
            Vec::new()
        }
    }
}

/// Whether `later` is at most `within` after `start`, both as [`started`] tells them.
pub(crate) fn starts_within(within: Duration, start: &str, later: &str) -> bool {
    // Linux counts in hundredths of a second (`USER_HZ`), macOS in seconds.
    let unit = if cfg!(target_os = "linux") { 100.0 } else { 1.0 };
    let (Ok(start), Ok(later)) = (start.parse::<f64>(), later.parse::<f64>()) else { return false };
    (0.0..=within.as_secs_f64()).contains(&((later - start) / unit))
}

/// Whether `pid` is in session `sid`. A session's id can't go to another process while anything is left in it.
pub(super) fn in_session(sid: libc::pid_t, pid: u32) -> bool {
    session(pid) == Some(sid)
}

/// Kills every process group `listed` has in `session`, like the one an MCP server starts for itself (Codex does). Each
/// group is read from a process then checked to be in the session: a group never spans two, so one that ended since the
/// listing isn't signalled under an id another process took.
pub(super) fn end_groups(session: libc::pid_t, listed: &[JobProcess]) {
    let mut ended = Vec::new();
    for process in listed {
        let Ok(pid) = libc::pid_t::try_from(process.pid) else { continue };
        // SAFETY: getpgid only reads the process table.
        let group = unsafe { libc::getpgid(pid) };
        if group <= 0 || ended.contains(&group) || !in_session(session, process.pid) {
            continue;
        }
        // SAFETY: kill only sends a signal, to a group of the owned session.
        if unsafe { libc::kill(-group, libc::SIGKILL) } == -1 {
            tracing::debug!(
                group,
                error = format!("{:#}", std::io::Error::last_os_error()),
                "couldn't end a program's process group"
            );
        }
        ended.push(group);
    }
}

/// The sessions of their own that processes under `leader` run in, the way Codex runs each command (its MCP servers
/// stay in its own session).
pub async fn sessions_under(leader: u32) -> Result<Vec<libc::pid_t>> {
    Ok(sessions_in(&list_processes().await?, leader))
}

/// Ends every group in the sessions of their own under `leader` but those in `kept`: the commands a stopped Codex turn
/// left running, without ending what an earlier turn left on purpose.
pub async fn end_sessions_under(leader: u32, kept: &[libc::pid_t]) -> Result<()> {
    let listed = list_processes().await?;
    for sid in sessions_in(&listed, leader).into_iter().filter(|sid| !kept.contains(sid)) {
        end_groups(sid, &listed);
    }
    Ok(())
}

pub(super) fn sessions_in(listed: &[JobProcess], leader: u32) -> Vec<libc::pid_t> {
    let Some(own) = session(leader) else { return Vec::new() };
    let mut sessions: Vec<_> = descendants(listed, leader).iter().filter_map(|p| session(p.pid)).collect();
    sessions.sort_unstable();
    sessions.dedup();
    sessions.retain(|sid| *sid != own);
    sessions
}

/// The program leads its process group and its session (`own_tree`), under the same id.
pub(super) struct Tree {
    pub(super) group: Option<libc::pid_t>,
    /// What it started in groups of their own is still to be ended through this ([`end_groups`]).
    pub(super) session: Option<libc::pid_t>,
}

impl Tree {
    pub(super) fn new(child: &Child) -> Result<Self> {
        let pid = child.id().context("the program exited before process ownership was established")?;
        let leader = libc::pid_t::try_from(pid)?;
        Ok(Self { group: Some(leader), session: Some(leader) })
    }

    pub(super) fn interrupt(&self) {
        let Some(group) = self.group else { return };
        // SAFETY: as in `terminate`; the group is still owned and only receives a signal.
        unsafe { libc::kill(-group, libc::SIGTERM) };
    }

    pub(super) fn terminate(&mut self) -> std::io::Result<()> {
        let Some(group) = self.group.take() else { return Ok(()) };
        // SAFETY: spawn put this still-owned, unreaped child in its own process group.
        // A negative PID signals that group. No pointer or shared memory is involved.
        if unsafe { libc::kill(-group, libc::SIGKILL) } == -1 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error);
            }
        }
        Ok(())
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        if let Err(error) = self.terminate() {
            tracing::warn!(error = format!("{error:#}"), "couldn't release a program's process group");
        }
        // Dropped without `Process::kill`: the rest of its session takes a listing, off this (maybe the runtime's) thread.
        let Some(session) = self.session.take() else { return };
        let sweep = move || match ps().output().map_err(anyhow::Error::from).and_then(|output| listed(&output)) {
            Ok(listed) => end_groups(session, &listed),
            Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't list a program's processes"),
        };
        // Not `thread::spawn`, which panics when no thread can start: a panic here, maybe while unwinding, would abort.
        if let Err(error) = std::thread::Builder::new().spawn(sweep) {
            tracing::warn!(error = format!("{error:#}"), "couldn't end a program's process groups");
        }
    }
}
