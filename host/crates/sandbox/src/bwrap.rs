//! Linux: bubblewrap (`bwrap`), Codex's Linux sandbox (`vendor/codex/UPSTREAM.md`), used wherever it can run.
//!
//! The tree runs in new user, PID and IPC namespaces with a mount namespace built from the policy: the whole disk
//! read-only (`--ro-bind / /`), writable roots bound read-write, locked paths inside them bound read-only again,
//! hidden folders replaced by an empty tmpfs (hidden files by `/dev/null`), and paths revealed inside a hidden
//! folder bound back. Mounts go shallow to deep, so a deeper rule wins, as on macOS; a lock only keeps a path from
//! being written, so one inside a hidden folder stays hidden. Locked paths that don't exist
//! yet can't be mounted over, so they stay with the [`crate::locks::Snapshot`] (as does renaming a folder away
//! from a locked path inside it). A hidden path that doesn't exist yet can't be mounted over either: the nearest
//! folder above it that exists (unless a hidden tmpfs covers it already) is replaced by a tmpfs with its current entries bound back, then made read-only, so
//! nothing that appears there later (the hidden path, made by a process outside) is seen inside, as with Landlock.
//!
//! With the network off, Codex's seccomp filter (`seccomp.rs` in `codex-rs/linux-sandbox`) is installed before
//! `bwrap` runs, where Codex installs it in a second stage inside: it refuses every socket but a Unix one and the
//! calls that use them, so `bwrap` needs no network namespace (whose setup the filter would refuse).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use crate::policy::{Network, Policy};
use crate::{Error, Support};

/// Where `bwrap` is looked for: system folders only, never a folder on `PATH` a user or an agent could write to.
const SYSTEM_BINS: &[&str] = &["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap", "/usr/sbin/bwrap"];

/// The command that installs it, named when it is missing.
pub(crate) const INSTALL: &str = "sudo apt install bubblewrap";

/// What the probe runs: the namespaces and every option a real command line can use, so a `bwrap` too old for one
/// of them (`--perms` came in 0.5.0) counts as one that can't run.
const PROBE: &[&str] = &[
    "--new-session",
    "--die-with-parent",
    "--unshare-user",
    "--unshare-pid",
    "--unshare-ipc",
    "--ro-bind",
    "/",
    "/",
    "--dev",
    "/dev",
    "--bind-try",
    "/dev/shm",
    "/dev/shm",
    "--proc",
    "/proc",
    "--perms",
    "000",
    "--tmpfs",
    "/tmp",
    "--bind",
    "/dev/null",
    "/tmp/w",
    "--symlink",
    "w",
    "/tmp/l",
    "--remount-ro",
    "/tmp",
    "--cap-drop",
    "ALL",
    "--",
    "/bin/true",
];

/// Whether `bwrap` can run here, and where it is; why not, otherwise.
pub(crate) fn status() -> &'static Result<PathBuf, String> {
    static STATUS: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    STATUS.get_or_init(|| {
        let Some(bin) = SYSTEM_BINS.iter().map(PathBuf::from).find(|p| p.is_file()) else {
            return Err(format!("bubblewrap isn't installed (`{INSTALL}`)"));
        };
        // The namespaces every sandbox uses: refused where unprivileged user namespaces are (Ubuntu 24.04's
        // AppArmor restriction, `kernel.unprivileged_userns_clone=0`, some containers).
        // Under the same abstract-socket scope as a real tree, so a `bwrap` that can't run inside one (a setuid one
        // where user namespaces are off: the scope's `no_new_privs` drops its setuid) counts as one that can't run.
        let mut command = Command::new(&bin);
        command.args(PROBE).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let scope = crate::linux::abstract_scope()
            .map_err(|e| format!("the abstract-socket scope couldn't be set up ({e})"))?;
        if let Some(scope) = &scope {
            crate::linux::restrict_in_child(&mut command, scope);
        }
        let probe = command.output();
        match probe {
            Ok(out) if out.status.success() => Ok(bin),
            Ok(out) => {
                let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                Err(format!(
                    "bubblewrap can't create the namespaces it needs here, or is too old ({said}); on Ubuntu 24.04 \
                     and later, AppArmor restricts unprivileged user namespaces"
                ))
            }
            Err(e) => Err(format!("bubblewrap didn't start: {e}")),
        }
    })
}

/// The gaps left with bubblewrap.
pub(crate) fn support() -> Support {
    let mut reasons = vec![
        "settings files that don't exist yet (an agent's or git's) are removed after each turn instead of refused"
            .to_string(),
    ];
    if abstract_bus_open() {
        reasons.push(
            "this session's bus listens on an abstract address, which the sandbox can't keep an agent from before \
             Linux 6.12: through it an agent could have programs run outside the sandbox (update the kernel, or run \
             the session bus at a path, as a systemd user session does)"
                .into(),
        );
    }
    Support::Partial(reasons)
}

/// Whether this session's bus is at an abstract address that this kernel can't scope out of a tree (before Linux 6.12).
pub(crate) fn abstract_bus_open() -> bool {
    !crate::linux::scopes_abstract_sockets() && crate::keyring::bus_is_abstract()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    // A path with several rules keeps the first of these: hiding wins, then locking.
    Hide,
    // The nearest existing folder above a hidden path that doesn't exist yet.
    Mask,
    Lock,
    Write,
    Read,
}

/// The hidden, writable or readable rule `path` falls under: the deepest one at or above it, hiding winning a tie
/// (as Landlock's `state_of`). Only the readable paths that get a mount count: one outside every hidden folder
/// changes nothing, so a writable root above it still decides.
fn nearest(path: &Path, policy: &Policy) -> Option<Rule> {
    let hidden = policy.hidden.iter().map(|p| (p, Rule::Hide));
    let writable = policy.writable.iter().map(|p| (p, Rule::Write));
    let readable = policy.readable.iter().filter(|p| under(p, &policy.hidden)).map(|p| (p, Rule::Read));
    hidden
        .chain(writable)
        .chain(readable)
        .filter(|(p, _)| path.starts_with(p))
        .min_by_key(|&(p, rule)| (std::cmp::Reverse(p.components().count()), rule))
        .map(|(_, rule)| rule)
}

/// `bwrap` and its arguments for running `argv` under `policy` (resolved).
pub(crate) fn argv(bin: &Path, policy: &Policy, argv: &[OsString]) -> Result<Vec<OsString>, Error> {
    let mut out: Vec<OsString> = vec![bin.into()];
    let mut push = |args: &[&OsStr]| out.extend(args.iter().map(|a| a.to_os_string()));
    push(&["--new-session".as_ref(), "--die-with-parent".as_ref()]);
    push(&["--ro-bind".as_ref(), "/".as_ref(), "/".as_ref()]);
    push(&["--dev".as_ref(), "/dev".as_ref(), "--bind-try".as_ref(), "/dev/shm".as_ref(), "/dev/shm".as_ref()]);
    push(&["--proc".as_ref(), "/proc".as_ref()]);
    out.extend(mounts(policy)?);
    let tail: [&OsStr; 7] = [
        "--unshare-user".as_ref(),
        "--unshare-pid".as_ref(),
        "--unshare-ipc".as_ref(),
        "--cap-drop".as_ref(),
        "ALL".as_ref(),
        "--".as_ref(),
        argv[0].as_ref(),
    ];
    out.extend(tail.iter().map(|a| a.to_os_string()));
    out.extend(argv[1..].iter().cloned());
    Ok(out)
}

/// The policy's mounts, shallow to deep.
fn mounts(policy: &Policy) -> Result<Vec<OsString>, Error> {
    let masks = masks(policy)?;
    let mut rules: Vec<(&Path, Rule)> = policy
        .hidden
        .iter()
        .map(|p| (p.as_path(), Rule::Hide))
        .chain(masks.iter().map(|p| (p.as_path(), Rule::Mask)))
        .chain(policy.writable.iter().map(|p| (p.as_path(), Rule::Write)))
        // Reading is the default: a readable path matters only inside a hidden one.
        .chain(policy.readable.iter().filter(|p| under(p, &policy.hidden)).map(|p| (p.as_path(), Rule::Read)))
        // Locked paths outside the writable roots are read-only anyway, and inside a hidden one stay hidden.
        .chain(
            policy.locked.iter().filter(|p| nearest(p, policy) == Some(Rule::Write)).map(|p| (p.as_path(), Rule::Lock)),
        )
        .collect();
    // By path within a depth, so a path's rules are neighbours and `dedup` leaves it one.
    rules.sort_by_key(|&(path, rule)| (path.components().count(), path, rule));
    rules.dedup_by_key(|(path, _)| *path);

    let mut out: Vec<OsString> = Vec::new();
    let mut arg = |parts: &[&OsStr]| out.extend(parts.iter().map(|a| a.to_os_string()));
    for &(path, rule) in &rules {
        let Ok(meta) = std::fs::symlink_metadata(path) else { continue };
        // A path the tree can swap for a symlink would move the mount elsewhere (Codex fails the same way).
        let swappable = crosses_writable_symlink(path, &policy.writable);
        match rule {
            Rule::Hide if swappable => {
                return Err(Error::Unenforceable(format!("{} crosses a symlink in a writable folder", path.display())));
            }
            Rule::Hide if meta.is_dir() => {
                // Folders opened again inside can be walked into, nothing else.
                let opened =
                    rules.iter().any(|(other, r)| *r != Rule::Hide && other.starts_with(path) && *other != path);
                arg(&[
                    "--perms".as_ref(),
                    if opened { "111" } else { "000" }.as_ref(),
                    "--tmpfs".as_ref(),
                    path.as_ref(),
                ]);
            }
            Rule::Hide => arg(&["--ro-bind".as_ref(), "/dev/null".as_ref(), path.as_ref()]),
            Rule::Mask => {
                let parts = mask(policy, path, &meta)?;
                arg(&parts.iter().map(OsString::as_os_str).collect::<Vec<_>>());
            }
            Rule::Write => arg(&["--bind".as_ref(), path.as_ref(), path.as_ref()]),
            Rule::Read if !swappable => arg(&["--ro-bind".as_ref(), path.as_ref(), path.as_ref()]),
            Rule::Lock if !swappable && !meta.file_type().is_symlink() => {
                arg(&["--ro-bind".as_ref(), path.as_ref(), path.as_ref()]);
            }
            // Left to the snapshot.
            Rule::Read | Rule::Lock => {}
        }
    }
    // Last, once every mount inside them is in place.
    for path in &masks {
        out.extend(["--remount-ro".into(), path.into()]);
    }
    Ok(out)
}

/// The nearest existing folder above each hidden path that doesn't exist yet, unless that folder is hidden itself
/// (its tmpfs covers the path already). A folder revealed or made writable inside a hidden one is a live bind of
/// the real folder, so it gets a mask too.
fn masks(policy: &Policy) -> Result<Vec<PathBuf>, Error> {
    let mut out: Vec<PathBuf> = Vec::new();
    for hidden in &policy.hidden {
        // Only a path that doesn't exist needs its folder covered: one this user can't even look at (a root-only
        // `/run/podman`) is out of the tree's reach as it is, and its folder can't be listed to cover it.
        if !std::fs::symlink_metadata(hidden).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            continue;
        }
        let Some(parent) = hidden.ancestors().skip(1).find(|a| std::fs::symlink_metadata(a).is_ok()) else {
            continue;
        };
        if nearest(parent, policy) == Some(Rule::Hide) {
            continue;
        }
        // A read-only tmpfs over a writable folder would stop every new file there.
        let writable = policy.writable.iter().any(|root| parent.starts_with(root));
        if parent == Path::new("/") || writable || crosses_writable_symlink(parent, &policy.writable) {
            return Err(Error::Unenforceable(format!(
                "{} doesn't exist and the folder above it can't be covered",
                hidden.display()
            )));
        }
        if !out.iter().any(|p| p == parent) {
            out.push(parent.to_path_buf());
        }
    }
    Ok(out)
}

/// A tmpfs over `path` with its current entries bound back, each as writable as it was.
fn mask(policy: &Policy, path: &Path, meta: &std::fs::Metadata) -> Result<Vec<OsString>, Error> {
    use std::os::unix::fs::PermissionsExt;
    let io = |e: std::io::Error| Error::Io(path.to_path_buf(), e);
    let mut out: Vec<OsString> = vec![
        "--perms".into(),
        format!("{:o}", meta.permissions().mode() & 0o7777).into(),
        "--tmpfs".into(),
        path.into(),
    ];
    for entry in std::fs::read_dir(path).map_err(io)? {
        let child = entry.map_err(io)?.path();
        let kind = std::fs::symlink_metadata(&child).map_err(io)?.file_type();
        if kind.is_symlink() {
            let target = std::fs::read_link(&child).map_err(io)?;
            out.extend(["--symlink".into(), target.into(), child.into_os_string()]);
            continue;
        }
        let writable =
            policy.writable.iter().any(|w| child.starts_with(w)) && !policy.locked.iter().any(|l| child.starts_with(l));
        out.extend([if writable { "--bind" } else { "--ro-bind" }.into(), child.clone().into(), child.into()]);
    }
    Ok(out)
}

/// Whether locked `path` (resolved) gets its own read-only mount that no rename inside the tree can move: it exists,
/// isn't a symlink, and sits straight inside a writable root that is itself a mount no rename can move (not inside
/// another writable root, or straight inside one: a plain folder between them would move both mounts with it).
pub(crate) fn mounts_read_only(path: &Path, policy: &Policy) -> bool {
    let fixed = |root: &Path| {
        policy.writable.iter().all(|outer| !root.starts_with(outer) || outer == root || root.parent() == Some(outer))
    };
    nearest(path, policy) == Some(Rule::Write)
        && path.parent().is_some_and(|parent| policy.writable.iter().any(|w| w == parent) && fixed(parent))
        && std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink())
        && !crosses_writable_symlink(path, &policy.writable)
}

fn under(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root) && path != root)
}

/// Whether a folder between a writable root and `path` (or `path` itself) is now a symlink.
fn crosses_writable_symlink(path: &Path, writable: &[PathBuf]) -> bool {
    path.ancestors()
        .take_while(|a| writable.iter().any(|root| a.starts_with(root) && a != root))
        .any(|a| std::fs::symlink_metadata(a).is_ok_and(|m| m.file_type().is_symlink()))
}

/// The seccomp filter for `policy`, when its network is off.
pub(crate) fn filter(policy: &Policy) -> Result<Option<seccompiler::BpfProgram>, Error> {
    if policy.network == Network::On {
        return Ok(None);
    }
    network_off().map(Some).map_err(|e| Error::Unenforceable(format!("seccomp: {e}")))
}

/// Codex's `NetworkSeccompMode::Restricted`: no socket but a Unix one, none of the calls that use one, and no
/// `ptrace`, `process_vm_*`, `request_key` or `io_uring`. On x86-64 no x32 call either: their numbers carry
/// `X32_BIT` under the same arch, so the rules (exact x86-64 numbers) would miss them, and no network namespace
/// stands behind the filter.
fn network_off() -> Result<seccompiler::BpfProgram, seccompiler::Error> {
    use seccompiler::{SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule};
    use std::collections::BTreeMap;

    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    for nr in [
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_request_key,
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
        libc::SYS_connect,
        libc::SYS_accept,
        libc::SYS_accept4,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_getpeername,
        libc::SYS_getsockname,
        libc::SYS_shutdown,
        libc::SYS_sendto,
        libc::SYS_sendmmsg,
        libc::SYS_recvmmsg,
        libc::SYS_getsockopt,
        libc::SYS_setsockopt,
    ] {
        rules.insert(nr, vec![]);
    }
    let unix_only = || -> Result<SeccompRule, seccompiler::Error> {
        let not_unix = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Ne, libc::AF_UNIX as u64)?;
        Ok(SeccompRule::new(vec![not_unix])?)
    };
    rules.insert(libc::SYS_socket, vec![unix_only()?]);
    rules.insert(libc::SYS_socketpair, vec![unix_only()?]);
    let arch = if cfg!(target_arch = "x86_64") {
        seccompiler::TargetArch::x86_64
    } else if cfg!(target_arch = "aarch64") {
        seccompiler::TargetArch::aarch64
    } else {
        return Err(seccompiler::Error::Backend(seccompiler::BackendError::InvalidTargetArch(
            std::env::consts::ARCH.into(),
        )));
    };
    let filter = SeccompFilter::new(rules, SeccompAction::Allow, SeccompAction::Errno(libc::EPERM as u32), arch)?;
    let program: seccompiler::BpfProgram = filter.try_into().map_err(seccompiler::Error::Backend)?;
    if cfg!(target_arch = "x86_64") {
        return Ok(no_x32().into_iter().chain(program).collect());
    }
    Ok(program)
}

/// The x32 ABI's syscall numbers are the x86-64 ones plus this bit.
const X32_BIT: u32 = 0x4000_0000;

/// Refuses every x32 call, then falls through to the program after it (which loads the arch again).
fn no_x32() -> [seccompiler::sock_filter; 3] {
    use seccompiler::sock_filter;
    // BPF_LD | BPF_W | BPF_ABS, BPF_JMP | BPF_JGE | BPF_K and BPF_RET | BPF_K (linux/filter.h).
    const LOAD_WORD: u16 = 0x20;
    const JUMP_IF_AT_LEAST: u16 = 0x35;
    const RETURN: u16 = 0x06;
    [
        // The syscall number is `seccomp_data`'s first field.
        sock_filter { code: LOAD_WORD, jt: 0, jf: 0, k: 0 },
        sock_filter { code: JUMP_IF_AT_LEAST, jt: 0, jf: 1, k: X32_BIT },
        sock_filter { code: RETURN, jt: 0, jf: 0, k: libc::SECCOMP_RET_ERRNO | libc::EPERM as u32 },
    ]
}

/// Installs `filter` in the child, after `fork` and before `exec` (`prctl` and `seccomp` only).
pub(crate) fn filter_in_child(command: &mut Command, filter: &seccompiler::BpfProgram) {
    use std::os::unix::process::CommandExt;
    let filter = filter.clone();
    // SAFETY: the closure only makes the `prctl` and `seccomp` system calls on memory prepared before the fork.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            seccompiler::apply_filter(&filter).map_err(|e| std::io::Error::other(e.to_string()))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(args: &[OsString]) -> String {
        args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn deeper_rules_are_mounted_after_the_ones_above() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["project/.git/hooks", "data/bots/one", "data/token-dir"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::read_only()
            .write(dir.join("project"))
            .lock(dir.join("project/.git/hooks"))
            .lock(dir.join("project/.mcp.json"))
            .hide(dir.join("data"))
            .reveal(dir.join("data/bots/one"))
            .resolved()
            .unwrap();
        let plan = joined(&mounts(&policy).unwrap());
        let at = |s: &str| plan.find(s).unwrap_or_else(|| panic!("{s} in {plan}"));
        let d = dir.display();
        assert!(at(&format!("--perms 111 --tmpfs {d}/data")) < at(&format!("--ro-bind {d}/data/bots/one")));
        assert!(at(&format!("--bind {d}/project {d}/project")) < at(&format!("--ro-bind {d}/project/.git/hooks")));
        assert!(!plan.contains(".mcp.json"), "a missing locked path is the snapshot's: {plan}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_path_hidden_and_locked_stays_hidden_whatever_else_is_at_its_depth() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["project/keys", "project/other"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::default()
            .write(dir.join("project"))
            .hide(dir.join("project/keys"))
            .lock(dir.join("project/keys"))
            .hide(dir.join("project/other"))
            .resolved()
            .unwrap();
        let plan = joined(&mounts(&policy).unwrap());
        let d = dir.display();
        assert!(plan.contains(&format!("--tmpfs {d}/project/keys")), "{plan}");
        assert!(!plan.contains(&format!("--ro-bind {d}/project/keys")), "the hidden folder is bound back: {plan}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_hidden_path_that_doesnt_exist_yet_covers_the_folder_above_it() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home/project")).unwrap();
        std::fs::write(dir.join("home/.profile"), "").unwrap();
        std::os::unix::fs::symlink("project", dir.join("home/link")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::default()
            .write(dir.join("home/project"))
            .hide(dir.join("home/.aws"))
            .hide(dir.join("home/.config/gh"))
            .resolved()
            .unwrap();
        let plan = joined(&mounts(&policy).unwrap());
        let at = |s: &str| plan.find(s).unwrap_or_else(|| panic!("{s} in {plan}"));
        let d = dir.display();
        assert_eq!(plan.matches(&format!("--tmpfs {d}/home ")).count(), 1, "one mask for both: {plan}");
        let tmpfs = at(&format!("--tmpfs {d}/home "));
        assert!(tmpfs < at(&format!("--ro-bind {d}/home/.profile {d}/home/.profile")));
        assert!(tmpfs < at(&format!("--symlink project {d}/home/link")));
        assert!(tmpfs < at(&format!("--bind {d}/home/project {d}/home/project")));
        assert!(plan.ends_with(&format!("--remount-ro {d}/home")), "{plan}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_locked_path_inside_a_hidden_folder_isnt_bound_back() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-lock-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project/secrets")).unwrap();
        std::fs::create_dir_all(dir.join("project/kept")).unwrap();
        std::fs::write(dir.join("project/secrets/config"), "").unwrap();
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::default()
            .write(dir.join("project"))
            .hide(dir.join("project/secrets"))
            .lock(dir.join("project/secrets/config"))
            .write(dir.join("project/kept"))
            .lock(dir.join("project/kept"))
            .resolved()
            .unwrap();
        let plan = joined(&mounts(&policy).unwrap());
        let d = dir.display();
        assert!(plan.contains(&format!("--perms 000 --tmpfs {d}/project/secrets")), "nothing reopened: {plan}");
        assert!(!plan.contains(&format!("{d}/project/secrets/config")), "the locked file is bound back: {plan}");
        assert!(plan.contains(&format!("--ro-bind {d}/project/kept {d}/project/kept")), "locking wins: {plan}");
        assert!(!plan.contains(&format!("--bind {d}/project/kept")), "{plan}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_locked_path_under_a_readable_one_that_reopens_nothing_is_still_bound_read_only() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-lock-readable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project/docs")).unwrap();
        std::fs::write(dir.join("project/docs/config"), "").unwrap();
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::default()
            .write(dir.join("project"))
            .reveal(dir.join("project/docs"))
            .lock(dir.join("project/docs/config"))
            .resolved()
            .unwrap();
        let plan = joined(&mounts(&policy).unwrap());
        let d = dir.display();
        assert!(plan.contains(&format!("--ro-bind {d}/project/docs/config {d}/project/docs/config")), "{plan}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_hidden_path_inside_a_revealed_folder_is_masked() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-reveal-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data/public")).unwrap();
        std::fs::write(dir.join("data/public/readme"), "").unwrap();
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::default()
            .hide(dir.join("data"))
            .reveal(dir.join("data/public"))
            .hide(dir.join("data/public/.secret"))
            .hide(dir.join("data/other/.secret"))
            .resolved()
            .unwrap();
        let plan = joined(&mounts(&policy).unwrap());
        let at = |s: &str| plan.find(s).unwrap_or_else(|| panic!("{s} in {plan}"));
        let d = dir.display();
        assert!(at(&format!("--perms 111 --tmpfs {d}/data ")) < at(&format!("--tmpfs {d}/data/public ")));
        assert!(at(&format!("--tmpfs {d}/data/public ")) < at(&format!("--ro-bind {d}/data/public/readme")));
        assert!(plan.ends_with(&format!("--remount-ro {d}/data/public")), "{plan}");
        assert!(!plan.contains(&format!("--remount-ro {d}/data ")), "the hidden folder covers it: {plan}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_hidden_path_inside_a_writable_folder_in_a_hidden_one_is_refused() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-write-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data/bots/one")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::default()
            .hide(dir.join("data"))
            .write(dir.join("data/bots/one"))
            .hide(dir.join("data/bots/one/.secret"))
            .resolved()
            .unwrap();
        assert!(matches!(mounts(&policy), Err(Error::Unenforceable(_))));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_network_off_filter_builds() {
        assert!(network_off().is_ok());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_network_off_filter_refuses_x32_calls_first() {
        let program = network_off().unwrap();
        assert_eq!(program[..3], no_x32(), "x32 numbers would slip past the x86-64 rules");
    }

    #[test]
    fn the_probe_tries_every_option_a_command_line_uses() {
        let dir = std::env::temp_dir().join(format!("codync-bwrap-options-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["project/.git", "home/project", "data/public"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(dir.join("project/.git/config"), "").unwrap();
        std::fs::write(dir.join("project/.env"), "").unwrap();
        std::os::unix::fs::symlink("project", dir.join("home/link")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let policy = Policy::default()
            .write(dir.join("project"))
            .write(dir.join("home/project"))
            .lock(dir.join("project/.git/config"))
            .hide(dir.join("project/.env"))
            .hide(dir.join("data"))
            .reveal(dir.join("data/public"))
            .hide(dir.join("home/.aws"))
            .resolved()
            .unwrap();
        let line = argv(Path::new("/usr/bin/bwrap"), &policy, &["/bin/true".into()]).unwrap();
        for option in line.iter().filter_map(|a| a.to_str()).filter(|a| a.starts_with("--")) {
            assert!(PROBE.contains(&option), "the probe doesn't try {option}, so an old bwrap would pass it");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
