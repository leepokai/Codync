//! A memory-capped child holds a single Boa realm. Each JSON line advances it by one slice.
use super::limits::{SCRIPT_REPLY_CAP, SCRIPT_WALL};
use crate::hub::Hub;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// The child's subcommand. `main` dispatches it before the async runtime starts, so the child caps its memory while it
/// has one thread (#784).
pub const ARG: &str = "workflow-script";

pub(super) struct Process {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Process {
    pub(super) fn start() -> Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(ARG);
        Self::spawn(command)
    }

    fn spawn(mut command: Command) -> Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("couldn't start the workflow script")?;
        let input = child.stdin.take().context("missing workflow input")?;
        let output = BufReader::new(child.stdout.take().context("missing workflow output")?);
        Ok(Self { child, input, output })
    }

    pub(super) fn slice(&mut self, request: &WorkerRequest) -> Result<WorkerReply> {
        let mut bytes = serde_json::to_vec(request)?;
        bytes.push(b'\n');
        let result = self.exchange(&bytes, SCRIPT_WALL)?;
        serde_json::from_slice(&result).context("This workflow's script didn't finish")
    }

    fn exchange(&mut self, bytes: &[u8], wall: std::time::Duration) -> Result<Vec<u8>> {
        let Self { child, input, output } = self;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let written = input.write_all(bytes);
                let mut reply = Vec::new();
                let read = output.take((SCRIPT_REPLY_CAP + 1) as u64).read_until(b'\n', &mut reply);
                let _ = tx.send((written, read, reply));
            });
            let Ok((written, read, reply)) = rx.recv_timeout(wall) else {
                let _ = child.kill();
                return Err(ChildEnd::TimedOut.into());
            };
            if reply.len() > SCRIPT_REPLY_CAP {
                return Err(ChildEnd::TooMuch.into());
            }
            if reply.is_empty() || written.is_err() {
                // EOF can precede the exit status. Give the OS a bounded chance to report the signal.
                for _ in 0..20 {
                    if let Some(status) = child.try_wait()? {
                        if !status.success() {
                            return Err(ChildEnd::crashed(status).into());
                        }
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                written?;
                read?;
                return Err(ChildEnd::Crashed { signal: None }.into());
            }
            read?;
            Ok(reply)
        })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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

pub fn worker() -> Result<()> {
    cap_memory();
    let mut engine = None;
    let mut output = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let request = serde_json::from_str(&line?)?;
        let reply = super::script_run::answer(&mut engine, request)
            .unwrap_or_else(|e| WorkerReply { error: Some(e.to_string()), ..Default::default() });
        serde_json::to_writer(&mut output, &reply)?;
        output.write_all(b"\n")?;
        output.flush()?;
        if reply.error.is_some() {
            break;
        }
    }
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
    pub(super) total: Option<i64>,
    pub(super) script: String,
    pub(super) payload: String,
    pub(super) calls: Vec<WorkerCall>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct WorkerCall {
    pub(super) tokens: i64,
    pub(super) index: i64,
    pub(super) status: String,
    pub(super) output: Option<String>,
    pub(super) error: Option<String>,
    pub(super) schema: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct WorkerFresh {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) worker: Option<super::executor::Request>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) optional: bool,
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

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct WorkerNote {
    pub(super) kind: String,
    pub(super) text: String,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct WorkerReply {
    pub(super) cancelled: Vec<i64>,
    pub(super) pending: bool,
    pub(super) fresh: Vec<WorkerFresh>,
    pub(super) notes: Vec<WorkerNote>,
    pub(super) fatal: Option<String>,
    pub(super) phase: Option<String>,
    pub(super) output: Option<String>,
    pub(super) error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{ChildEnd, Process};
    fn exchange(command: std::process::Command, bytes: &[u8], wall: Duration) -> anyhow::Result<Vec<u8>> {
        Process::spawn(command)?.exchange(bytes, wall)
    }
    use std::time::Duration;

    const WALL: Duration = Duration::from_secs(30);

    #[cfg(unix)]
    #[test]
    fn an_unresponsive_child_is_reaped_at_the_slice_deadline() {
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-c", "exec sleep 30"]);
        let error = exchange(command, &[], Duration::from_millis(50)).expect_err("deadline");
        assert_eq!(error.downcast_ref::<ChildEnd>(), Some(&ChildEnd::TimedOut));
    }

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
