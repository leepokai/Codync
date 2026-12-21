//! The background service on Windows: the per-user Run key starts the host at
//! sign-in through `codync-hostw.exe`, which keeps it running without a console
//! window (`src/bin/codync-hostw.rs`).

use super::{current_exe, data_dir, wait_for_host_exit};
use anyhow::{Context, Result, bail, ensure};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = crate::environment::Environment::current().windows_value();
const SUPERVISOR: &str = crate::environment::Environment::current().supervisor();
const HOST: &str = "codync-host.exe";

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
/// Out of the job of whoever ran `install` (Node puts its children in a job that
/// dies with it, and the service must outlive the app that installed it).
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Whether the service runner (`codync-hostw.exe`) started this process; it sets `CODYNC_SERVICE`.
pub fn started_by_service() -> bool {
    std::env::var_os("CODYNC_SERVICE").is_some()
}

/// Stops the running service. Its configuration stays for a later start; a
/// manually started `codync-host serve` is left alone.
pub fn stop() -> Result<()> {
    // Not running is fine; `/T` takes the host and its agents with the supervisor.
    let _ = Command::new("taskkill")
        .args(["/F", "/T", "/IM", SUPERVISOR])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    wait_for_host_exit()
}

pub fn start() -> Result<()> {
    let (program, args) = configured()?;
    spawn_supervisor(&program, &args)
}

fn spawn_supervisor(program: &Path, args: &[String]) -> Result<()> {
    // No inherited pipes: the supervisor never exits, and whoever ran `install` (the app) would
    // wait on them forever.
    keep_std_handles_from_children();
    let spawn = |flags| {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    spawn(detached | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| spawn(detached))
        .with_context(|| format!("starting {}", program.display()))?;
    Ok(())
}

/// `Stdio::null()` only sets the child's own std handles: Rust's `Command` on Windows still passes every inheritable
/// handle of this process on to it, and this process's stdout and stderr are the pipes whoever ran `install` reads. Held
/// open by the supervisor, which never exits, they kept the app's `execFile` waiting out its 2-minute limit after every
/// install (#1275). This process starts nothing that needs them, so none of its std handles is inherited any more.
fn keep_std_handles_from_children() {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let streams =
        [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()];
    for handle in streams.into_iter().filter(|h| !h.is_null()) {
        // SAFETY: `handle` is one of this process's own std handles, open for its whole life; only its inherit flag
        // changes.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
            // Not a handle that can be inherited (a console): nothing would keep it open.
            tracing::debug!(error = format!("{:#}", std::io::Error::last_os_error()), "kept a std handle inheritable");
        }
    }
}

/// Refuse to replace one installation while restarting a service owned by another.
pub fn require_executable(expected: &Path) -> Result<()> {
    let (supervisor, _) = configured()?;
    if supervisor.with_file_name(HOST).canonicalize()? != expected.canonicalize()? {
        bail!("the installed service runs another host binary; run that binary's update command");
    }
    Ok(())
}

/// Registers the host to start at sign-in and starts it now.
pub fn install(port: u16) -> Result<()> {
    let supervisor = current_exe().context("locating the codync-host binary")?.with_file_name(SUPERVISOR);
    ensure!(supervisor.is_file(), "{} is missing; reinstall Codync", supervisor.display());
    std::fs::create_dir_all(data_dir()).context("creating the data directory")?;
    stop()?;
    super::ensure_port_free(port)?;
    let args = ["serve".to_owned(), "--port".to_owned(), port.to_string()];
    let command = format!("\"{}\" {}", supervisor.display(), args.join(" "));
    // The registry API, not `reg.exe`: its output is in the console's code page (GBK, Shift-JIS…).
    windows_registry::CURRENT_USER
        .create(RUN_KEY)
        .and_then(|key| key.set_string(VALUE, &command))
        .with_context(|| format!("adding the host to HKCU\\{RUN_KEY}"))?;
    // Started from these arguments, not read back from the Run key: security software can drop
    // the entry, and the host should still run now.
    if !installed() {
        eprintln!(
            "Windows didn't keep HKCU\\{RUN_KEY}\\{VALUE} (security software may block it), so the host won't start at sign-in."
        );
    }
    spawn_supervisor(&supervisor, &args)
}

/// Where Windows keeps a Run entry's on/off, as Task Manager's Startup apps switch sets it.
const STARTUP_APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Whether Windows starts the host at sign-in. The desktop app keeps it in step with its Open at login
/// (docs/guides/updates.md#at-login); the Run entry stays, so the app still finds and starts the service.
pub fn set_login_start(on: bool) -> Result<()> {
    windows_registry::CURRENT_USER
        .create(STARTUP_APPROVED)
        .and_then(|key| key.set_bytes(VALUE, windows_registry::Type::Bytes, &startup_approved(on)))
        .with_context(|| format!("setting HKCU\\{STARTUP_APPROVED}\\{VALUE}"))
}

/// The value's first byte is 2 for on and 3 for off; the rest is when it was turned off (left 0).
const fn startup_approved(on: bool) -> [u8; 12] {
    let mut value = [0; 12];
    value[0] = if on { 2 } else { 3 };
    value
}

/// Best effort: every step tolerates "already gone".
pub fn uninstall() {
    let _ = windows_registry::CURRENT_USER.create(RUN_KEY).and_then(|key| key.remove_value(VALUE));
    let _ = stop();
}

pub fn installed() -> bool {
    configured().is_ok()
}

/// The supervisor and arguments the Run key starts.
fn configured() -> Result<(PathBuf, Vec<String>)> {
    let value = windows_registry::CURRENT_USER
        .open(RUN_KEY)
        .and_then(|key| key.get_string(VALUE))
        .context("the host service isn't installed")?;
    parse_run_value(&value).context("cannot read the installed host service")
}

/// `"C:\…\codync-hostw.exe" serve --port 19222` → its parts.
fn parse_run_value(value: &str) -> Option<(PathBuf, Vec<String>)> {
    let (program, args) = value.trim().strip_prefix('"')?.split_once('"')?;
    Some((program.into(), args.split_whitespace().map(str::to_owned).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_run_value() {
        let (program, args) =
            parse_run_value("\"C:\\Users\\李\\Codync\\codync-hostw.exe\" serve --port 19222").unwrap();
        assert_eq!(program, PathBuf::from("C:\\Users\\李\\Codync\\codync-hostw.exe"));
        assert_eq!(args, ["serve", "--port", "19222"]);
    }
}
