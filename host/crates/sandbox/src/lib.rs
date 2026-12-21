//! Run a process tree under an OS sandbox. No agent or app knowledge: the caller says what is writable, locked
//! and hidden; this crate turns it into the kernel's rules at spawn time, in milliseconds and independent of how
//! big the folders are.
//!
//! | OS | Backend | |
//! | --- | --- | --- |
//! | macOS | Seatbelt (`sandbox-exec`), deny-default rules from Codex | [`Support::Full`] |
//! | Linux with `bwrap` and user namespaces | bubblewrap, from Codex (+ its seccomp filter: no socket but a Unix one with the network off, no VM socket with it on) | [`Support::Partial`]: locked paths that don't exist yet are restored, not refused |
//! | Other Linux 5.13+ | Landlock | [`Support::Partial`]: locked paths are restored, not blocked; older ABIs lack more |
//! | Windows 11 with MXC (24H2/25H2, August 2026 update+) | MXC `ProcessContainer`, through [`exec`] only | [`Support::Partial`]: locked paths whose folder is renamed or missing are restored, not refused; no links |
//! | Older Windows, others | none | [`Support::Unsupported`] |
//!
//! ```no_run
//! use codync_sandbox::{Policy, wrap};
//! let policy = Policy::read_only().write("/Users/me/project").lock("/Users/me/project/.git/hooks");
//! let wrapped = wrap(&policy, &["claude".into(), "--version".into()])?;
//! let mut command = std::process::Command::new(&wrapped.argv[0]);
//! command.args(&wrapped.argv[1..]);
//! wrapped.guard.configure(&mut command); // after the caller's own env changes
//! let status = command.status()?; // keep `wrapped.guard` alive until the spawn returns
//! wrapped.guard.restore_locked(); // after the tree is done (a no-op where the kernel blocks locked writes)
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod env;
mod locks;
#[cfg(any(windows, test))]
mod mxc_rules;
mod policy;
#[cfg(unix)]
mod restore;
#[cfg(windows)]
mod restore_windows;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
mod bwrap;
#[cfg(target_os = "linux")]
mod keyring;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod relay;
#[cfg(target_os = "linux")]
mod seccomp;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub use env::EnvFilter;
pub use locks::{Restored, Snapshot};
pub use policy::{Network, Policy, temp_folders};
#[cfg(target_os = "linux")]
pub use relay::{ARG as RELAY_ARG, enter as enter_relay};

/// How much of a [`Policy`] this computer's kernel can enforce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Support {
    Full,
    /// Enforced, with the listed gaps (plain sentences, shown to people).
    Partial(Vec<String>),
    /// Not enforced at all: [`wrap`] fails. The reason is a plain sentence.
    Unsupported(String),
}

impl Support {
    pub fn is_usable(&self) -> bool {
        !matches!(self, Self::Unsupported(_))
    }

    /// The gaps or the reason, joined into one sentence list.
    pub fn reason(&self) -> String {
        match self {
            Self::Full => String::new(),
            Self::Partial(reasons) => reasons.join("; "),
            Self::Unsupported(reason) => reason.clone(),
        }
    }
}

/// Which kernel mechanism enforces the policy here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Seatbelt,
    Bubblewrap,
    Landlock,
    /// Windows: Microsoft's MXC `ProcessContainer`.
    Mxc,
    None,
}

impl Backend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Seatbelt => "seatbelt",
            Self::Bubblewrap => "bubblewrap",
            Self::Landlock => "landlock",
            Self::Mxc => "mxc",
            Self::None => "none",
        }
    }
}

/// The backend in use: on Linux bubblewrap wherever it can run, else Landlock.
pub fn backend() -> Backend {
    #[cfg(target_os = "macos")]
    return Backend::Seatbelt;
    #[cfg(target_os = "linux")]
    return if bwrap::status().is_ok() { Backend::Bubblewrap } else { Backend::Landlock };
    #[cfg(windows)]
    return if windows::probe().is_usable() { Backend::Mxc } else { Backend::None };
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    return Backend::None;
}

/// Linux: the kernel's Landlock ABI version, 0 when it has none or it is turned off. Version 3 (Linux 6.2) is the first
/// that keeps a read-only file from being truncated.
#[cfg(target_os = "linux")]
pub fn landlock_abi() -> i64 {
    linux::abi()
}

/// Windows: whether this process runs without a signed-in desktop (session 0: a service, SSH), where programs that
/// need one (PowerShell, x64 programs on ARM64) can't start in the container.
#[cfg(windows)]
pub fn without_desktop() -> bool {
    windows::in_session_zero()
}

/// What this computer can enforce. Cached after the first call (macOS runs `sandbox-exec` once).
pub fn probe() -> Support {
    #[cfg(target_os = "macos")]
    return macos::probe();
    #[cfg(target_os = "linux")]
    return linux::probe();
    #[cfg(windows)]
    return windows::probe();
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    return Support::Unsupported("Sandbox isn't supported on this operating system yet".into());
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sandbox paths must be absolute: {0}")]
    RelativePath(PathBuf),
    #[error("too much to keep read-only under {0} (16 MiB / 4000 entries at most)")]
    LockedTooLarge(PathBuf),
    #[error("{0}: {1}")]
    Io(PathBuf, #[source] std::io::Error),
    #[error("{0}")]
    Unsupported(String),
    #[error("this computer can't enforce it: {0}")]
    Unenforceable(String),
    #[error("Landlock: {0}")]
    Landlock(String),
    #[error("MXC: {0}")]
    Mxc(String),
    #[error("nothing to run")]
    EmptyCommand,
}

impl Error {
    /// A short category for analytics, never with paths in it.
    pub fn category(&self) -> &'static str {
        match self {
            Self::RelativePath(_) => "relative_path",
            Self::LockedTooLarge(_) => "locked_too_large",
            Self::Io(..) => "io",
            Self::Unsupported(_) => "unsupported",
            Self::Unenforceable(_) => "unenforceable",
            Self::Landlock(_) => "landlock",
            Self::Mxc(_) => "mxc",
            Self::EmptyCommand => "empty_command",
        }
    }
}

/// A command line to run under the sandbox, and what the spawn needs from it.
pub struct Wrapped {
    /// The program and arguments to run (on macOS, `sandbox-exec` and its profile, then the original).
    pub argv: Vec<OsString>,
    pub guard: Guard,
}

/// What a sandboxed spawn needs kept alive and done around it.
pub struct Guard {
    env: EnvFilter,
    snapshot: Snapshot,
    #[cfg(target_os = "linux")]
    child: Child,
}

/// What the child does between `fork` and `exec` (Linux).
#[cfg(target_os = "linux")]
enum Child {
    /// Restricts itself with this Landlock ruleset and the seccomp filter ([`seccomp`]).
    Landlock { ruleset: std::os::fd::OwnedFd, filter: seccompiler::BpfProgram },
    /// Before `bwrap` runs: scopes abstract Unix sockets (Linux 6.12+, where there is a scope) and installs the
    /// seccomp filter ([`seccomp`]).
    Bubblewrap { scope: Option<std::os::fd::OwnedFd>, filter: seccompiler::BpfProgram },
}

impl Guard {
    /// Drops the filtered environment variables and (Linux) applies the ruleset in the child. Call it after the
    /// caller's own `env` changes; keep the guard alive until the spawn returns.
    pub fn configure(&self, command: &mut Command) {
        self.env.apply(command);
        #[cfg(target_os = "linux")]
        match &self.child {
            Child::Landlock { ruleset, filter } => {
                linux::restrict_in_child(command, ruleset);
                seccomp::install_in_child(command, filter);
            }
            Child::Bubblewrap { scope, filter } => {
                if let Some(scope) = scope {
                    linux::restrict_in_child(command, scope);
                }
                seccomp::install_in_child(command, filter);
            }
        }
    }

    /// Puts back the locked paths the tree changed, where the kernel couldn't block it; returns them. Call it after
    /// each unit of work and when the tree exits.
    pub fn restore_locked(&self) -> Restored {
        self.snapshot.restore()
    }
}

/// Prepares `argv` to run under `policy`. Fails, never runs unsandboxed, when this computer can't enforce it.
///
/// Not on Windows: MXC starts the tree itself, so a helper process runs it through [`exec`] instead.
///
/// Spawn it from a thread that outlives the tree (an async runtime's worker, a process's main thread), never one
/// that may end first (`spawn_blocking`'s, which the runtime retires when idle): bubblewrap's `--die-with-parent`
/// is Linux's parent-death signal, which follows the thread that spawned `bwrap`, so the whole tree is killed when
/// that thread ends. [`exec`], through a helper process, has no such limit.
pub fn wrap(policy: &Policy, argv: &[OsString]) -> Result<Wrapped, Error> {
    let support = probe();
    if let Support::Unsupported(reason) = support {
        return Err(Error::Unsupported(reason));
    }
    #[cfg(target_os = "linux")]
    if policy.keyring && backend() == Backend::Bubblewrap {
        return Err(Error::Unsupported(
            "the keyring is kept in reach only through `exec`, which runs its proxy".into(),
        ));
    }
    #[cfg(target_os = "linux")]
    if matches!(policy.network, Network::Ports(_)) && backend() == Backend::Bubblewrap {
        return Err(Error::Unsupported("localhost ports are set up only through `exec`, which relays them".into()));
    }
    prepare(policy, argv)
}

/// [`wrap`] once its checks pass: resolves `policy` and turns it into the kernel's rules.
fn prepare(policy: &Policy, argv: &[OsString]) -> Result<Wrapped, Error> {
    if argv.is_empty() {
        return Err(Error::EmptyCommand);
    }
    let policy = policy.resolved()?;
    let started = std::time::Instant::now();
    let wrapped = wrap_resolved(&policy, argv)?;
    tracing::debug!(backend = backend().as_str(), micros = started.elapsed().as_micros(), "sandbox prepared");
    Ok(wrapped)
}

/// Applies `policy` to this process and replaces it with `argv` (for a helper the app puts in front of a command
/// line). Returns only on failure. The thread that spawned this process must outlive it, as for [`wrap`].
///
/// On Windows it starts `argv` in an MXC process container with this process's stdio, folder and environment (minus
/// the filtered variables), waits, and exits with its code. The container's job dies with this process, so killing
/// the helper kills the tree.
#[cfg(windows)]
pub fn exec(policy: &Policy, argv: &[OsString]) -> Error {
    match windows::run(policy, argv) {
        Ok(code) => std::process::exit(code),
        Err(e) => e,
    }
}

/// Runs `argv` under `policy` in place of this process (for a helper the app puts in front of a command line):
/// Seatbelt and Landlock apply to this process, which becomes the program. Returns only on failure.
///
/// Under bubblewrap this process stays as the tree's parent instead: it spawns `bwrap` from its own main thread and
/// exits with the tree's status once it ends. `bwrap`'s `--die-with-parent` follows the thread that spawned it, so
/// exec'ing into `bwrap` would tie the tree to whichever thread of the app spawned this helper (an async runtime's
/// blocking-pool thread ends when idle, and takes the tree with it). Kept as the parent, the helper ties it to
/// itself: a signal that ends the helper still ends the whole tree.
#[cfg(unix)]
pub fn exec(policy: &Policy, argv: &[OsString]) -> Error {
    use std::os::unix::process::CommandExt;
    #[cfg(target_os = "linux")]
    if backend() == Backend::Bubblewrap {
        return run_bubblewrap(policy, argv);
    }
    let wrapped = match wrap(policy, argv) {
        Ok(wrapped) => wrapped,
        Err(e) => return e,
    };
    let mut command = Command::new(&wrapped.argv[0]);
    command.args(&wrapped.argv[1..]);
    wrapped.guard.configure(&mut command);
    Error::Io(PathBuf::from(&wrapped.argv[0]), command.exec())
}

/// [`exec`] under bubblewrap: spawns the tree, with the keyring proxy beside it when the policy asks for it, waits,
/// stops the proxy, and exits with the tree's status.
#[cfg(target_os = "linux")]
fn run_bubblewrap(policy: &Policy, argv: &[OsString]) -> Error {
    let mut policy = policy.clone();
    let proxy = if policy.keyring {
        match keyring::start() {
            Ok(proxy) => proxy,
            Err(e) => return e,
        }
    } else {
        None
    };
    // The proxy's folder is bound back in for this tree alone; the runtime folder around it stays hidden. Without a
    // proxy (no runtime folder to hide the bus behind) the tree keeps `keyring` and reaches the bus as it is.
    if let Some(proxy) = &proxy {
        policy.writable.push(proxy.dir().to_path_buf());
        policy.keyring = false;
    }
    let relay = match relay_of(&mut policy) {
        Ok(relay) => relay,
        Err(e) => return e,
    };
    let argv = relay.as_ref().map_or_else(|| argv.to_vec(), |(relay, exe)| relay.argv(exe, argv));
    let wrapped = match prepare(&policy, &argv) {
        Ok(wrapped) => wrapped,
        Err(e) => return e,
    };
    let mut command = Command::new(&wrapped.argv[0]);
    command.args(&wrapped.argv[1..]);
    wrapped.guard.configure(&mut command);
    if let Some(proxy) = &proxy {
        command.env("DBUS_SESSION_BUS_ADDRESS", proxy.address());
    }
    if let Some((relay, _)) = &relay {
        relay.configure(&mut command);
    }
    let status = command.spawn().and_then(|mut child| {
        if let Some((relay, _)) = relay {
            relay.run();
        }
        child.wait()
    });
    // `exit` runs no destructors: the proxy stops and its folder goes here.
    drop(proxy);
    match status {
        Ok(status) => std::process::exit(exit_code(status)),
        Err(e) => Error::Io(PathBuf::from(&wrapped.argv[0]), e),
    }
}

/// The relay of a tree held to some localhost ports, and the program inside that opens them (this one, which
/// `policy` then lets the tree read); none for any other.
#[cfg(target_os = "linux")]
fn relay_of(policy: &mut Policy) -> Result<Option<(relay::Relay, PathBuf)>, Error> {
    let Network::Ports(ports) = &policy.network else { return Ok(None) };
    if let Some(gap) = bwrap::net_gap() {
        return Err(Error::Unenforceable(gap.into()));
    }
    let relay = relay::Relay::new(ports)?;
    let exe = std::env::current_exe().map_err(|e| Error::Io("this program".into(), e))?;
    policy.readable.push(exe.clone());
    Ok(Some((relay, exe)))
}

/// Why this computer can't hold a tree to some localhost ports ([`Network::Ports`]), if it can't. A plain sentence.
pub fn ports_gap() -> Option<String> {
    #[cfg(target_os = "macos")]
    return None;
    #[cfg(target_os = "linux")]
    return bwrap::net_gap().map(str::to_owned);
    #[cfg(windows)]
    return Some(WINDOWS_PORTS.into());
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    return Some(probe().reason());
}

/// MXC opens all of loopback or none of it.
#[cfg(windows)]
pub(crate) const WINDOWS_PORTS: &str = "the Windows sandbox can't limit which local programs an agent connects to";

/// Why a policy that asks for the keyring ([`Policy::keyring`]) can't get it on this computer, if it can't: Linux under
/// bubblewrap with a session bus and no `xdg-dbus-proxy`. A plain sentence that names the fix.
pub fn keyring_gap() -> Option<String> {
    #[cfg(target_os = "linux")]
    if backend() == Backend::Bubblewrap {
        return keyring::gap();
    }
    None
}

/// Why a tree with the network on can reach this session's bus, and through it the service manager (which runs
/// programs outside the sandbox), if it can: Linux under bubblewrap hides the bus's folder, but a bus at an abstract
/// address has none, and only Linux 6.12's Landlock scope keeps a tree from it. A plain sentence that names the fixes.
pub fn session_bus_gap() -> Option<String> {
    #[cfg(target_os = "linux")]
    if backend() == Backend::Bubblewrap && bwrap::abstract_bus_open() {
        return Some(
            "this session's bus listens on an abstract address, which the sandbox can't keep an agent from on Linux \
             before 6.12; update the kernel to 6.12 or later, or run the session bus at a path (a systemd user \
             session does)"
                .into(),
        );
    }
    None
}

/// Whether this session's bus listens on an abstract address (Linux), which no folder hides: [`session_bus_gap`] says
/// whether the sandbox still keeps a tree from it.
pub fn session_bus_is_abstract() -> bool {
    #[cfg(target_os = "linux")]
    return keyring::bus_is_abstract();
    #[cfg(not(target_os = "linux"))]
    return false;
}

/// The status a parent that waited on a tree exits with: the tree's code, or a shell's 128 + its signal.
#[cfg(target_os = "linux")]
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// Copies the locked paths the kernel can't block writes to (Linux: those inside writable roots), so the caller
/// can put them back with [`Snapshot::restore`]. Empty where the kernel blocks them (macOS).
pub fn snapshot_locked(policy: &Policy) -> Result<Snapshot, Error> {
    if !matches!(backend(), Backend::Landlock | Backend::Bubblewrap | Backend::Mxc) {
        return Ok(Snapshot::default());
    }
    let policy = policy.resolved()?;
    Snapshot::take(&at_risk(&policy), &policy.writable)
}

/// The locked paths inside a writable root that the kernel doesn't keep read-only itself. Bubblewrap mounts an existing
/// one straight inside a writable root read-only (that root is a mount too, so neither can be renamed away): copying
/// it would only put back over the user's own later edits, and a big folder would fail the start.
fn at_risk(policy: &Policy) -> Vec<PathBuf> {
    policy
        .locked
        .iter()
        .filter(|l| policy.writable.iter().any(|w| l.starts_with(w)))
        .filter(|l| !mounted_read_only(l, policy))
        .cloned()
        .collect()
}

#[cfg(target_os = "linux")]
fn mounted_read_only(path: &Path, policy: &Policy) -> bool {
    backend() == Backend::Bubblewrap && bwrap::mounts_read_only(path, policy)
}

#[cfg(not(target_os = "linux"))]
fn mounted_read_only(_path: &Path, _policy: &Policy) -> bool {
    false
}

#[cfg(target_os = "macos")]
#[expect(clippy::unnecessary_wraps, reason = "one signature for every backend; Linux's can fail")]
fn wrap_resolved(policy: &Policy, argv: &[OsString]) -> Result<Wrapped, Error> {
    Ok(Wrapped {
        argv: macos::argv(policy, argv),
        guard: Guard { env: policy.env.clone(), snapshot: Snapshot::default() },
    })
}

#[cfg(target_os = "linux")]
fn wrap_resolved(policy: &Policy, argv: &[OsString]) -> Result<Wrapped, Error> {
    // Only the locked paths inside a writable root can change; the rest are read-only anyway. Bubblewrap mounts
    // the existing ones read-only; the snapshot still covers the missing ones and a folder renamed away.
    let snapshot = Snapshot::take(&at_risk(policy), &policy.writable)?;
    let env = policy.env.clone();
    if let Ok(bin) = bwrap::status() {
        // A tree that keeps `keyring` here has no proxy: a bus at an abstract address is its way to the keyring.
        let scope = if keyring::keeps_abstract_bus(policy) { None } else { linux::abstract_scope()? };
        let child = Child::Bubblewrap { scope, filter: seccomp::filter(policy)? };
        return Ok(Wrapped { argv: bwrap::argv(bin, policy, argv)?, guard: Guard { env, snapshot, child } });
    }
    let child = Child::Landlock { ruleset: linux::ruleset(policy)?, filter: seccomp::filter(policy)? };
    Ok(Wrapped { argv: argv.to_vec(), guard: Guard { env, snapshot, child } })
}

#[cfg(windows)]
fn wrap_resolved(_: &Policy, _: &[OsString]) -> Result<Wrapped, Error> {
    Err(Error::Unsupported("On Windows a sandboxed tree starts through `exec`, in a helper process".into()))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn wrap_resolved(_: &Policy, _: &[OsString]) -> Result<Wrapped, Error> {
    Err(Error::Unsupported("Sandbox isn't supported on this operating system yet".into()))
}
