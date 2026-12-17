//! Linux under bubblewrap: the session's secret store (the Secret Service, `org.freedesktop.secrets`) for a tree whose
//! policy asks for it ([`crate::Policy::keyring`]), and nothing else on the session bus. The user's runtime folder,
//! with the bus in it, is hidden, so the tree talks to the bus through `xdg-dbus-proxy` (Flatpak's filtering proxy)
//! on a socket of its own, which passes the Secret Service's calls and drops the rest (the service manager's
//! included). The proxy stops when the helper that started it ends: it holds the write end of a pipe whose read end
//! only the helper holds (`--fd`, the way Flatpak runs it).

use std::ffi::OsString;
use std::io::{PipeReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::Error;

/// Where `xdg-dbus-proxy` is looked for: system folders only, as for `bwrap`.
const SYSTEM_BINS: &[&str] = &["/usr/bin/xdg-dbus-proxy", "/bin/xdg-dbus-proxy", "/usr/local/bin/xdg-dbus-proxy"];

/// The command that installs it, named when it is missing.
const INSTALL: &str = "sudo apt install xdg-dbus-proxy";

/// The one service a tree reaches on the session bus.
const SECRETS: &str = "org.freedesktop.secrets";

/// The fd number the proxy gets its end of the pipe on.
const PROXY_FD: i32 = 3;

/// A running proxy and the private folder its socket is in; stopped and removed when dropped.
pub(crate) struct Proxy {
    child: Child,
    dir: PathBuf,
    /// Held open for the proxy's lifetime: closing it stops the proxy.
    _alive: PipeReader,
}

impl Proxy {
    /// The private folder the tree reaches the proxy's socket in.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The bus address the tree is given.
    pub(crate) fn address(&self) -> OsString {
        let mut address = OsString::from("unix:path=");
        address.push(self.dir.join("bus"));
        address
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        if let Err(e) = self.child.kill().and_then(|()| self.child.wait().map(drop)) {
            tracing::debug!(error = format!("{e:#}"), "couldn't stop the keyring proxy");
        }
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            tracing::debug!(error = format!("{e:#}"), "couldn't remove the keyring proxy's folder");
        }
    }
}

/// The user's runtime folder, the one a caller hides from every tree (it holds the bus): `XDG_RUNTIME_DIR`, or
/// `/run/user/<uid>` where a service manager left it unset (a host under `dbus-run-session`).
fn runtime_dir() -> Option<PathBuf> {
    // SAFETY: `getuid` has no preconditions and can't fail.
    let uid = unsafe { libc::getuid() };
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .or_else(|| Some(PathBuf::from(format!("/run/user/{uid}"))).filter(|dir| dir.is_dir()))
}

/// The session bus's address outside the sandbox, if this session has one.
fn session_bus() -> Option<OsString> {
    if let Some(address) = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").filter(|a| !a.is_empty()) {
        return Some(address);
    }
    let bus = runtime_dir()?.join("bus");
    bus.exists().then(|| {
        let mut address = OsString::from("unix:path=");
        address.push(bus);
        address
    })
}

/// Whether this session's bus listens on an abstract socket (`unix:abstract=…`, from an older or non-systemd session,
/// or `unix:tmpdir=` resolved by `dbus-daemon`): it has no path, so hiding the runtime folder doesn't hide it.
pub(crate) fn bus_is_abstract() -> bool {
    session_bus().is_some_and(|address| is_abstract(&address.to_string_lossy()))
}

/// Whether a tree under `policy` with no keyring proxy keeps abstract sockets in reach: only one that needs the keyring,
/// and only when the bus is at an abstract address (its one way to the Secret Service); any other keeps the scope.
pub(crate) fn keeps_abstract_bus(policy: &crate::Policy) -> bool {
    policy.keyring && bus_is_abstract()
}

/// Whether one of the bus `address`'s entries (`;`-separated, keys `,`-separated) is an abstract Unix socket.
fn is_abstract(address: &str) -> bool {
    address.split(';').any(|entry| {
        entry.strip_prefix("unix:").is_some_and(|keys| keys.split(',').any(|key| key.starts_with("abstract=")))
    })
}

fn bin() -> Option<PathBuf> {
    SYSTEM_BINS.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Why a tree that asks for the keyring can't reach it here, if it can't: a session bus behind a runtime folder, with
/// no proxy to filter it.
pub(crate) fn gap() -> Option<String> {
    (session_bus().is_some() && runtime_dir().is_some() && bin().is_none()).then(|| {
        format!("xdg-dbus-proxy isn't installed (`{INSTALL}`), which lets an agent's sign-in reach the keyring here")
    })
}

/// Starts the proxy in a new private folder in the user's runtime folder, once it listens. The runtime folder is the
/// one place a caller hides from every tree (it holds the bus itself), so only the tree this proxy is for, which gets
/// its folder bound back, reaches it; a shared temporary folder would hand it to every tree. `None` when this session
/// has no bus, or no runtime folder: then nothing hides the bus, and the tree reaches it as it is.
pub(crate) fn start() -> Result<Option<Proxy>, Error> {
    let (Some(bus), Some(runtime)) = (session_bus(), runtime_dir()) else { return Ok(None) };
    let Some(bin) = bin() else { return Err(Error::Unsupported(gap().unwrap_or_default())) };
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let dir = runtime.join(format!("codync-keyring-{}-{nanos}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| Error::Io(dir.clone(), e))?;
    let started = spawn(&bin, &bus, &dir);
    if started.is_err()
        && let Err(e) = std::fs::remove_dir_all(&dir)
    {
        tracing::debug!(error = format!("{e:#}"), "couldn't remove the keyring proxy's folder");
    }
    started.map(Some)
}

fn spawn(bin: &Path, bus: &OsString, dir: &Path) -> Result<Proxy, Error> {
    let io = |e| Error::Io(bin.to_path_buf(), e);
    let (mut alive, ready) = std::io::pipe().map_err(io)?;
    let fd = ready.as_raw_fd();
    let mut command = Command::new(bin);
    command
        .arg(bus)
        .arg(dir.join("bus"))
        .args(["--filter", &format!("--talk={SECRETS}"), &format!("--fd={PROXY_FD}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    // SAFETY: the closure only makes raw syscalls (no allocation, no locks), which is what `pre_exec` allows. `fd`
    // stays open in the parent until after the spawn.
    unsafe {
        command.pre_exec(move || {
            // `dup2` onto itself would keep close-on-exec set, so that case clears it instead.
            let moved = if fd == PROXY_FD { libc::fcntl(fd, libc::F_SETFD, 0) } else { libc::dup2(fd, PROXY_FD) };
            if moved < 0 || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(io)?;
    drop(ready);
    // The proxy writes one byte once it listens; an end of file means it stopped first.
    let mut byte = [0u8; 1];
    if !matches!(alive.read(&mut byte), Ok(1)) {
        if let Err(e) = child.kill().and_then(|()| child.wait().map(drop)) {
            tracing::debug!(error = format!("{e:#}"), "couldn't stop the keyring proxy");
        }
        return Err(Error::Unsupported("the keyring proxy didn't start".into()));
    }
    Ok(Proxy { child, dir: dir.to_path_buf(), _alive: alive })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_abstract_bus_address_is_told_from_a_path() {
        assert!(is_abstract("unix:abstract=/tmp/dbus-AbC,guid=0123"));
        assert!(is_abstract("unix:path=/run/user/1000/bus;unix:guid=1,abstract=/tmp/dbus-x"));
        assert!(!is_abstract("unix:path=/run/user/1000/bus"));
        assert!(!is_abstract("unix:path=/tmp/abstract=odd"));
        assert!(!is_abstract("tcp:host=localhost,port=1"));
    }
}
