//! Linux: Landlock, applied in the child between `fork` and `exec`.
//!
//! The ruleset is built in the parent (it opens the rule paths); the child only calls `prctl` and
//! `landlock_restrict_self`, both async-signal-safe. Landlock only grants access, so "everything but the hidden
//! paths" is granted folder by folder down to each hidden path, and locked paths inside writable roots are kept by
//! a [`crate::locks::Snapshot`] instead.

use std::fs;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use landlock::{
    ABI, Access, AccessFs, AccessNet, BitFlags, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset, RulesetAttr,
    RulesetCreatedAttr, Scope,
};

use crate::policy::{Network, Policy};
use crate::{Error, Support};

/// Why a tree under Landlock can't be held to some ports: its rules name a port, never an address, and no UDP.
pub(crate) const LANDLOCK_PORTS: &str = "limiting the network needs bubblewrap (`sudo apt install bubblewrap`)";

const NO_LANDLOCK: &str = "this Linux kernel has no Landlock (it needs 5.13 or later, turned on)";

/// The newest Landlock ABI this backend knows; older kernels get what they support (best effort).
const TARGET: ABI = ABI::V6;

/// Devices every shell writes.
const DEVICES: &[&str] = &["/dev/null", "/dev/zero", "/dev/full", "/dev/tty", "/dev/ptmx", "/dev/pts", "/dev/shm"];

/// The kernel's Landlock ABI version, 0 when it has none or it is turned off.
pub(crate) fn abi() -> i64 {
    static ABI_VERSION: OnceLock<i64> = OnceLock::new();
    *ABI_VERSION.get_or_init(|| {
        // SAFETY: LANDLOCK_CREATE_RULESET_VERSION with a null attribute only returns the version.
        let version =
            unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<libc::c_void>(), 0usize, 1u32) };
        version.max(0)
    })
}

/// Bubblewrap where it can run; else Landlock, whose gaps then say what bubblewrap would close and why it can't.
pub(crate) fn probe() -> Support {
    match crate::bwrap::status() {
        Ok(_) => crate::bwrap::support(),
        Err(why) => match support(abi()) {
            Support::Partial(mut reasons) => {
                reasons.insert(0, format!("Landlock is used, as {why}"));
                Support::Partial(reasons)
            }
            Support::Unsupported(_) => Support::Unsupported(format!("{NO_LANDLOCK}, and {why}")),
            Support::Full => Support::Full,
        },
    }
}

fn support(abi: i64) -> Support {
    if abi < 1 {
        return Support::Unsupported(NO_LANDLOCK.into());
    }
    let mut reasons = vec![
        "files kept read-only inside writable folders (git hooks, agent settings) are put back after each turn \
         instead of blocked"
            .to_string(),
        "hidden sockets stay reachable: the programs listening on them (the session's services, container daemons) \
         can act outside the sandbox"
            .to_string(),
    ];
    if abi < 2 {
        reasons.push("moving files between folders fails (Linux 5.19 lifts this)".into());
    }
    if abi < 3 {
        reasons.push("read-only files can still be truncated (Linux 6.2 blocks this)".into());
    }
    if abi < 4 {
        reasons.push("the network can't be turned off (Linux 6.7 blocks TCP)".into());
    } else {
        reasons.push("turning the network off blocks TCP only".into());
    }
    Support::Partial(reasons)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Read,
    Write,
    Hidden,
}

fn rights(state: State) -> BitFlags<AccessFs> {
    match state {
        State::Read => AccessFs::from_read(TARGET),
        State::Write => AccessFs::from_all(TARGET),
        State::Hidden => BitFlags::empty(),
    }
}

/// The Landlock ruleset for `policy` (resolved), ready for [`restrict_in_child`].
pub(crate) fn ruleset(policy: &Policy) -> Result<OwnedFd, Error> {
    let abi = abi();
    if abi < 1 {
        return Err(Error::Unsupported(support(abi).reason()));
    }
    // Same as under bubblewrap: a hidden path that doesn't exist yet inside a writable folder is refused, since the
    // folder above it would get no grant of its own and every new file there would fail.
    let missing = |h: &&PathBuf| fs::symlink_metadata(h).is_err();
    if let Some(hidden) =
        policy.hidden.iter().filter(missing).find(|h| policy.writable.iter().any(|w| h.starts_with(w)))
    {
        return Err(Error::Unenforceable(format!(
            "{} doesn't exist and sits inside a writable folder, which Landlock can't keep from freezing",
            hidden.display()
        )));
    }
    let landlock = |e: landlock::RulesetError| Error::Landlock(e.to_string());
    let mut ruleset = Ruleset::default().set_compatibility(CompatLevel::BestEffort);
    ruleset = ruleset.handle_access(AccessFs::from_all(TARGET)).map_err(landlock)?;
    if matches!(policy.network, Network::Ports(_)) {
        return Err(Error::Unenforceable(LANDLOCK_PORTS.into()));
    }
    if policy.network == Network::Off {
        if abi < 4 {
            return Err(Error::Unenforceable("turning the network off needs Linux 6.7".into()));
        }
        ruleset = ruleset.handle_access(AccessNet::from_all(TARGET)).map_err(landlock)?;
        ruleset = ruleset.scope(Scope::from_all(TARGET)).map_err(landlock)?;
    } else if !crate::keyring::keeps_abstract_bus(policy) {
        // Abstract sockets (a session bus at an `abstract=` address) have no path to hide; Linux 6.12 scopes them. A tree
        // that needs the keyring keeps them when the bus is at one: Landlock runs no proxy, so the bus is its only way to
        // the Secret Service (and one at a path stays in reach here anyway).
        ruleset = ruleset.scope(Scope::AbstractUnixSocket).map_err(landlock)?;
    }
    let mut created = ruleset.create().map_err(landlock)?;
    for (path, access) in grants(policy) {
        let Ok(fd) = PathFd::new(&path) else { continue };
        let access = if path.is_dir() { access } else { access & AccessFs::from_file(TARGET) };
        created = created.add_rule(PathBeneath::new(fd, access)).map_err(landlock)?;
    }
    Option::<OwnedFd>::from(created).ok_or_else(|| Error::Unsupported(support(abi).reason()))
}

/// Whether this kernel keeps a tree from connecting to abstract Unix sockets made outside it (Landlock ABI 6, Linux
/// 6.12): they live in the network namespace, which a tree with the network on shares, so hiding a folder can't
/// reach them.
pub(crate) fn scopes_abstract_sockets() -> bool {
    abi() >= 6
}

/// A ruleset that only scopes abstract Unix sockets, for a tree under bubblewrap: no file access is handled, so
/// `bwrap` still mounts. `None` on a kernel without the scope.
pub(crate) fn abstract_scope() -> Result<Option<OwnedFd>, Error> {
    if !scopes_abstract_sockets() {
        return Ok(None);
    }
    let landlock = |e: landlock::RulesetError| Error::Landlock(e.to_string());
    let created = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .scope(Scope::AbstractUnixSocket)
        .map_err(landlock)?
        .create()
        .map_err(landlock)?;
    Ok(Option::<OwnedFd>::from(created))
}

/// Restricts the child to `ruleset` right before it runs its program.
pub(crate) fn restrict_in_child(command: &mut Command, ruleset: &OwnedFd) {
    let fd = ruleset.as_raw_fd();
    // SAFETY: the closure only makes two raw syscalls (no allocation, no locks), which is what `pre_exec` allows.
    // `fd` stays open in the parent until after the spawn (the guard holds it) and the child inherits it.
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::syscall(libc::SYS_landlock_restrict_self, fd, 0u32) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// The folder-by-folder grants: each path gets the rights every path below it shares, and the walk goes down only
/// toward a path with a rule of its own.
fn grants(policy: &Policy) -> Vec<(PathBuf, BitFlags<AccessFs>)> {
    // The devices come first so a policy rule on the same path wins (`state_of` takes the last of equals), and a
    // hidden path below one (`/dev/shm/x`) stays hidden. A hidden path that doesn't exist yet is kept too: what
    // appears there later must not be readable (its parent folder then gets no access of its own, as for any
    // hidden path).
    let mut rules: Vec<(PathBuf, State)> = DEVICES
        .iter()
        .map(|d| (PathBuf::from(d), State::Write))
        .chain(policy.readable.iter().map(|p| (p.clone(), State::Read)))
        .chain(policy.writable.iter().map(|p| (p.clone(), State::Write)))
        .chain(policy.hidden.iter().map(|p| (p.clone(), State::Hidden)))
        .collect();
    // One rule per path, the last: an earlier one on the same path (a folder both readable and writable) would
    // narrow the rights the folders above it share, leaving a writable folder unable to take new files.
    let mut seen = std::collections::HashSet::new();
    rules.reverse();
    rules.retain(|(path, _)| seen.insert(path.clone()));
    rules.reverse();
    let mut out = Vec::new();
    walk(Path::new("/"), &rules, &mut out);
    out
}

fn state_of(path: &Path, rules: &[(PathBuf, State)]) -> State {
    rules
        .iter()
        .filter(|(rule, _)| path.starts_with(rule))
        .max_by_key(|(rule, _)| rule.components().count())
        .map_or(State::Read, |(_, state)| *state)
}

fn walk(dir: &Path, rules: &[(PathBuf, State)], out: &mut Vec<(PathBuf, BitFlags<AccessFs>)>) {
    let state = state_of(dir, rules);
    let below: Vec<&(PathBuf, State)> = rules.iter().filter(|(rule, _)| rule.starts_with(dir) && rule != dir).collect();
    let shared = below.iter().fold(rights(state), |acc, (_, s)| acc & rights(*s));
    if !shared.is_empty() {
        out.push((dir.to_path_buf(), shared));
    }
    if below.is_empty() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        // A grant on a symlink would land on its target, which may be hidden or read-only; the target is reached
        // through its own grants instead.
        if entry.file_type().is_ok_and(|t| t.is_symlink()) {
            continue;
        }
        let child = entry.path();
        if below.iter().any(|(rule, _)| rule.starts_with(&child)) {
            walk(&child, rules, out);
        } else {
            let extra = rights(state) & !shared;
            if !extra.is_empty() {
                out.push((child, extra));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_paths_get_nothing_and_their_siblings_stay_readable() {
        let home = std::env::temp_dir().canonicalize().unwrap().join(format!("codync-landlock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        for dir in [".ssh", ".codync/bots/a", ".codync/data", "code"] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        std::os::unix::fs::symlink(home.join(".ssh"), home.join("keys")).unwrap();
        let policy = Policy::default()
            .hide(home.join(".ssh"))
            .hide(home.join(".codync"))
            .hide(home.join(".aws"))
            .write(home.join(".codync/bots/a"))
            .hide("/dev/shm/codync-secret");
        let grants = grants(&policy);
        let granted = |path: &Path| {
            grants.iter().filter(|(p, _)| path.starts_with(p)).fold(BitFlags::empty(), |a, (_, r)| a | *r)
        };
        assert!(granted(&home.join(".ssh/id")).is_empty());
        assert!(granted(&home.join(".codync/data/db")).is_empty());
        assert_eq!(granted(&home.join("code/x")), rights(State::Read));
        assert_eq!(granted(&home.join(".codync/bots/a/f")), rights(State::Write));
        assert!(granted(&home.join(".aws/credentials")).is_empty(), "a hidden path made later stays hidden");
        assert!(!grants.iter().any(|(p, _)| p == &home.join("keys")), "no grant through a symlink");
        assert!(granted(Path::new("/dev/shm/codync-secret")).is_empty(), "devices don't reopen hidden paths");
        assert_eq!(granted(Path::new("/dev/null")), rights(State::Write));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn old_kernels_say_what_they_lack() {
        assert!(matches!(support(0), Support::Unsupported(_)));
        let Support::Partial(reasons) = support(1) else { panic!() };
        assert!(reasons.iter().any(|r| r.contains("truncated")));
        let Support::Partial(reasons) = support(6) else { panic!() };
        assert!(!reasons.iter().any(|r| r.contains("truncated")));
        assert!(reasons.iter().any(|r| r.contains("sockets")), "no Landlock version limits connecting to a socket");
    }
}
