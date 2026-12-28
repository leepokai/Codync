//! The `workflow-script` child: one script replay in a process of its own, under a memory cap, so a script can't
//! hold the host's async runtime or the workflow gate. `run` spawns it from the host; `worker` is the child.

use super::limits::{SCRIPT_REPLY_CAP, SCRIPT_WALL};
use crate::hub::Hub;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

/// The child's subcommand. `main` dispatches it before the async runtime starts, so the child caps its memory while it
/// has one thread (#784).
pub const ARG: &str = "workflow-script";

/// Runs `request` in a new `workflow-script` child and returns its reply.
pub(super) fn run(request: &WorkerRequest) -> Result<WorkerReply> {
    let input = serde_json::to_vec(request)?;
    let exe = std::env::current_exe().context("couldn't find the host to run this script")?;
    let mut command = std::process::Command::new(exe);
    command.arg(ARG);
    let bytes = exchange(command, &input, SCRIPT_WALL)?;
    serde_json::from_slice(&bytes).context("This workflow's script didn't finish")
}

/// Starts `command`, writes `input` to its stdin and returns what it wrote to stdout once it exits within `wall`.
fn exchange(mut command: std::process::Command, input: &[u8], wall: std::time::Duration) -> Result<Vec<u8>> {
    use std::io::Write as _;
    let mut child = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("couldn't start the workflow script")?;
    let stdout = child.stdout.take().context("couldn't read the workflow script")?;
    let reader = std::thread::spawn(move || drain_stdout(stdout));
    // A child that ends before it has read `input` breaks the pipe: how it ended is the error, not the broken pipe.
    let written = child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(input));
    let bytes = finish_child(child, reader, wall)?;
    written?;
    Ok(bytes)
}

fn drain_stdout(mut stdout: std::process::ChildStdout) -> (Vec<u8>, bool) {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    let mut overflow = false;
    loop {
        match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if overflow {
                    continue;
                }
                let room = SCRIPT_REPLY_CAP.saturating_sub(bytes.len());
                if n > room {
                    bytes.extend_from_slice(&buf[..room]);
                    overflow = true;
                } else {
                    bytes.extend_from_slice(&buf[..n]);
                }
            }
        }
    }
    (bytes, overflow)
}

/// Why the `workflow-script` child gave no reply: the run's error, and `workflow_script_failed`'s `reason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChildEnd {
    /// It ran past `SCRIPT_WALL` and was killed.
    TimedOut,
    /// Its reply passed `SCRIPT_REPLY_CAP`.
    TooMuch,
    /// It exited unsuccessfully: `signal` is the signal that ended it, on Unix.
    Crashed { signal: Option<i32> },
}

impl ChildEnd {
    fn crashed(status: std::process::ExitStatus) -> Self {
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status);
        #[cfg(not(unix))]
        let signal = {
            let _ = status;
            None
        };
        Self::Crashed { signal }
    }

    const fn code(self) -> &'static str {
        match self {
            Self::TimedOut => "timed_out",
            Self::TooMuch => "too_much",
            Self::Crashed { .. } => "crashed",
        }
    }

    pub(super) fn report(self, hub: &Hub) {
        let mut props = serde_json::Map::new();
        props.insert("reason".into(), self.code().into());
        if let Self::Crashed { signal: Some(signal) } = self {
            props.insert("signal".into(), signal.into());
        }
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowScriptFailed, props);
    }
}

impl std::fmt::Display for ChildEnd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooMuch => "This workflow's script sent too much",
            Self::TimedOut | Self::Crashed { .. } => "This workflow's script didn't finish",
        })
    }
}

impl std::error::Error for ChildEnd {}

fn finish_child(
    mut child: std::process::Child,
    reader: std::thread::JoinHandle<(Vec<u8>, bool)>,
    wall: std::time::Duration,
) -> Result<Vec<u8>> {
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().context("couldn't watch the workflow script")? {
            break status;
        }
        if started.elapsed() > wall {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(ChildEnd::TimedOut.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let (bytes, overflow) = reader.join().map_err(|_| anyhow::anyhow!("couldn't read the workflow script"))?;
    if overflow {
        return Err(ChildEnd::TooMuch.into());
    }
    if !status.success() {
        return Err(ChildEnd::crashed(status).into());
    }
    Ok(bytes)
}

/// Entry point for `codync-host workflow-script`. Caps memory, runs one replay, writes JSON.
pub fn worker() -> Result<()> {
    cap_memory();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes)?;
    let request: WorkerRequest = serde_json::from_slice(&bytes)?;
    serde_json::to_writer(std::io::stdout(), &super::script_run::answer(request))?;
    Ok(())
}

fn cap_memory() {
    #[cfg(unix)]
    {
        let cap = super::limits::script_memory_limit(virtual_size());
        let limit = libc::rlimit { rlim_cur: cap, rlim_max: cap };
        // SAFETY: `setrlimit` changes only this process, and `limit` lives until the call returns.
        unsafe {
            let _ = libc::setrlimit(libc::RLIMIT_AS, std::ptr::from_ref(&limit));
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: the job is created for this process and only sets its memory limit.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return;
            }
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            let cap = super::limits::script_memory_limit(committed());
            limits.ProcessMemoryLimit = usize::try_from(cap).unwrap_or(usize::MAX);
            let size = u32::try_from(size_of_val(&limits)).unwrap_or(0);
            if SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::from_ref(&limits).cast(), size)
                == 0
            {
                return;
            }
            let _ = AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
}

/// Virtual address space this process already occupies.
/// Linux reports it. Other Unix hosts have no reading that `RLIMIT_AS` can sit above.
#[cfg(target_os = "linux")]
fn virtual_size() -> u64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/statm") else { return 0 };
    let Some(pages) = text.split_whitespace().next().and_then(|text| text.parse::<u64>().ok()) else {
        return 0;
    };
    // SAFETY: `sysconf` only reads the page size. It takes no pointer.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let Ok(page) = u64::try_from(page) else { return 0 };
    pages.saturating_mul(page)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn virtual_size() -> u64 {
    0
}

/// Memory this process has already committed. The job limit sits above it.
#[cfg(windows)]
fn committed() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `counters` is a valid buffer, and the handle is this process.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, counters.cb) };
    if ok == 0 {
        return 0;
    }
    u64::try_from(counters.PagefileUsage).unwrap_or(0)
}

#[derive(Serialize, Deserialize)]
pub(super) struct WorkerRequest {
    pub(super) script: String,
    pub(super) payload: String,
    pub(super) calls: Vec<WorkerCall>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct WorkerCall {
    pub(super) index: i64,
    pub(super) status: String,
    pub(super) output: Option<String>,
    pub(super) error: Option<String>,
    pub(super) schema: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct WorkerFresh {
    pub(super) index: i64,
    pub(super) kind: String,
    pub(super) bot: String,
    pub(super) prompt: String,
    pub(super) label: String,
    pub(super) phase: String,
    pub(super) schema: Option<String>,
    pub(super) target: String,
    pub(super) text: String,
    pub(super) fail: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct WorkerNote {
    pub(super) kind: String,
    pub(super) text: String,
}

#[derive(Serialize, Deserialize)]
pub(super) struct WorkerReply {
    pub(super) fresh: Vec<WorkerFresh>,
    pub(super) notes: Vec<WorkerNote>,
    pub(super) fatal: Option<String>,
    pub(super) phase: Option<String>,
    pub(super) output: Option<String>,
    pub(super) error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{ChildEnd, exchange};
    use std::time::Duration;

    const WALL: Duration = Duration::from_secs(30);

    #[test]
    fn a_long_child_reply_is_read_while_it_runs() {
        let bytes = exchange(bulk_writer(), &[], WALL).expect("reply");
        assert_eq!(bytes.len(), 200 * 1024);
    }

    /// A child that dies (as the `workflow-script` child aborted under its memory cap, #784) is a `crashed`
    /// `workflow_script_failed`, with the run's error unchanged.
    #[test]
    fn a_crashed_child_is_reported_as_crashed() {
        let error = exchange(crasher(), &[], WALL).expect_err("a crash fails");
        assert_eq!(error.to_string(), "This workflow's script didn't finish");
        assert_crashed(&error);
    }

    /// A child that dies before it has read a request larger than the pipe buffer is still a crash, not a broken pipe.
    #[test]
    fn a_child_that_dies_before_reading_is_reported_as_crashed() {
        let error = exchange(crasher(), &vec![b' '; 300 * 1024], WALL).expect_err("a crash fails");
        assert_eq!(error.to_string(), "This workflow's script didn't finish");
        assert_crashed(&error);
    }

    /// A child that exits fine without reading its request leaves the write's error.
    #[cfg(unix)]
    #[test]
    fn a_child_that_skips_its_request_fails_the_write() {
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-c", "exit 0"]);
        let error = exchange(command, &vec![b' '; 300 * 1024], WALL).expect_err("the write fails");
        assert!(error.downcast_ref::<std::io::Error>().is_some(), "{error:#}");
    }

    #[test]
    fn a_child_end_reports_its_reason_and_signal() {
        let sent = crate::analytics::tests::queued(|hub| {
            ChildEnd::Crashed { signal: Some(6) }.report(hub);
            ChildEnd::TimedOut.report(hub);
        });
        let failed: Vec<_> = sent.iter().filter(|e| e["event"] == "workflow_script_failed").collect();
        assert_eq!(failed.len(), 2, "{sent:?}");
        assert_eq!(failed[0]["properties"]["reason"], "crashed");
        assert_eq!(failed[0]["properties"]["signal"], 6);
        assert_eq!(failed[1]["properties"]["reason"], "timed_out");
        assert!(failed[1]["properties"].get("signal").is_none(), "{sent:?}");
    }

    fn assert_crashed(error: &anyhow::Error) {
        let end = error.downcast_ref::<ChildEnd>().copied().expect("a ChildEnd");
        assert_eq!(end.code(), "crashed");
        #[cfg(unix)]
        assert_eq!(end, ChildEnd::Crashed { signal: Some(libc::SIGKILL) });
    }

    /// Ends itself with SIGKILL on Unix without reading stdin; exits 3 on Windows. A signal macOS keeps no crash report
    /// for: SIGABRT left one, with its "quit unexpectedly" window, at every run.
    fn crasher() -> std::process::Command {
        #[cfg(unix)]
        {
            let mut command = std::process::Command::new("/bin/sh");
            command.args(["-c", "kill -KILL $$"]);
            command
        }
        #[cfg(windows)]
        {
            let mut command = std::process::Command::new("cmd.exe");
            command.args(["/C", "exit 3"]);
            command
        }
    }

    /// Writes 200 KiB of zeros to stdout. `dd` on Unix, PowerShell on Windows.
    fn bulk_writer() -> std::process::Command {
        #[cfg(unix)]
        {
            let mut command = std::process::Command::new("/bin/dd");
            command.args(["if=/dev/zero", "bs=1024", "count=200"]);
            command
        }
        #[cfg(windows)]
        {
            let mut command = std::process::Command::new("powershell.exe");
            command.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$out = [Console]::OpenStandardOutput(); $buf = New-Object byte[] 1024; foreach ($i in 1..200) { $out.Write($buf, 0, $buf.Length) }",
            ]);
            command
        }
    }
}
