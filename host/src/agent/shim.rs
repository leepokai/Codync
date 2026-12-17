//! Bots' agents outlive a host restart: each one runs under a shim (`codync_agent::shim`), so a host that stops
//! mid-turn (an update, a restart) leaves the agent working, and the next host takes the turn over where it is
//! (`Actor::adopt_turn`). Here: how shims start; the turns left to them are [`kept`].

mod kept;

pub use kept::Adoptions;
pub(crate) use kept::{Keeping, Kept, OpenSeg, Tie, Unkept, left_running, report, save, stop};

use crate::hub::Hub;
use codync_agent::acp::Acp;
use sha2::Digest as _;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static SHIM: OnceLock<codync_agent::shim::Shim> = OnceLock::new();

/// Bots' agents start under shims from now on: the running host only, so tests and one-off commands keep theirs.
pub async fn enable(hub: &Hub) {
    // The test suite's hosts keep their agents as their children (`tests/common`), so a stopped one leaves none behind.
    if !cfg!(unix) || std::env::var_os("CODYNC_AGENT_SHIMS").is_some_and(|v| v == "off") {
        return;
    }
    let folder = crate::service::data_dir().join("shim");
    match std::env::current_exe().and_then(|exe| program(&exe, &folder)) {
        Ok(program) => {
            warm(program.clone()).await;
            let shim = codync_agent::shim::Shim { program, args: vec![SUBCOMMAND.into()], dir: dir(), slice: slice() };
            let _ = SHIM.set(shim);
        }
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "agents won't outlive the host: its executable couldn't be copied"
            );
            report(hub, Keeping::Unavailable(Unavailable::NoCopy), None);
        }
    }
}

/// The systemd slice the operator puts agents in (`CODYNC_AGENT_SLICE`).
fn slice() -> Option<String> {
    slice_from(std::env::var_os("CODYNC_AGENT_SLICE"))
}

/// `value` as a slice; one systemd wouldn't take is ignored with a warning, or every agent would start without a shim.
fn slice_from(value: Option<std::ffi::OsString>) -> Option<String> {
    let value = value.filter(|v| !v.is_empty())?;
    match value.to_str() {
        Some(name) if codync_agent::shim::valid_slice(name) => Some(name.to_owned()),
        _ => {
            tracing::warn!(
                slice = %value.display(),
                "CODYNC_AGENT_SLICE isn't a slice name: agents start in the default slice"
            );
            None
        }
    }
}

/// Runs the shims' program once before any shim starts: macOS checks a new executable the first time it runs, which
/// on a busy Mac took longer than a shim may take to answer, so the agents started with the host ran without one.
/// Bounded, so a check that hangs never keeps the host from starting.
async fn warm(program: PathBuf) {
    let mut command = tokio::process::Command::new(program);
    command.arg("--version").stdout(std::process::Stdio::null()).kill_on_drop(true);
    match tokio::time::timeout(std::time::Duration::from_secs(30), command.status()).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => tracing::warn!(error = format!("{error:#}"), "couldn't run the shims' program"),
        Err(_) => tracing::warn!("the shims' program didn't answer --version in 30 s: stopped it"),
    }
}

/// Why bots' agents run without shims (`turn_kept`'s `unavailable`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unavailable {
    /// The host's executable couldn't be copied for shims to run.
    NoCopy,
    /// A shim didn't start: the agent started without one.
    NoStart,
}

/// Notes an agent started for a bot: one that should run under a shim but doesn't is reported, once per host.
pub(crate) fn started(hub: &Hub, backend: &str, acp: &Acp) {
    static REPORTED: AtomicBool = AtomicBool::new(false);
    if shim().is_some() && acp.socket().is_none() && !REPORTED.swap(true, Ordering::SeqCst) {
        report(hub, Keeping::Unavailable(Unavailable::NoStart), Some(backend));
    }
}

/// The program shims run: a copy of this host's executable in `folder`, so an install that replaces the installed one
/// (or, on Linux, can't write it while it runs) never touches a running shim. The copy before it goes; a shim still
/// running it keeps it readable until it ends.
fn program(exe: &Path, folder: &Path) -> std::io::Result<PathBuf> {
    let meta = std::fs::metadata(exe)?;
    let stamp = meta.modified()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = format!("codync-host-{}-{stamp}", meta.len());
    std::fs::create_dir_all(folder)?;
    let copy = folder.join(&name);
    if !copy.exists() {
        // Whole or not at all: a copy cut short is never run.
        let part = folder.join(format!(".{name}.{}", std::process::id()));
        std::fs::copy(exe, &part)?;
        std::fs::rename(&part, &copy)?;
    }
    for old in std::fs::read_dir(folder)?.flatten().map(|e| e.path()).filter(|p| *p != copy) {
        let _ = std::fs::remove_file(old);
    }
    Ok(copy)
}

/// The hidden `codync-host` subcommand that runs a shim.
pub const SUBCOMMAND: &str = "agent-shim";

/// How bots' agents start under shims, once [`enable`]d.
pub fn shim() -> Option<&'static codync_agent::shim::Shim> {
    SHIM.get()
}

fn enabled() -> bool {
    SHIM.get().is_some()
}

/// Where shims' sockets go: this host's own data folder, so a Dev or sandbox host never takes another's agents. A data
/// folder too deep for a socket path gets a folder of its own in this user's temporary folder instead.
fn dir() -> PathBuf {
    sockets_dir(&crate::service::data_dir())
}

fn sockets_dir(data: &Path) -> PathBuf {
    let own = data.join("shims");
    if codync_agent::shim::fits(&own) {
        return own;
    }
    let digest = sha2::Sha256::digest(data.as_os_str().as_encoded_bytes());
    let name = digest.iter().take(6).fold(String::from("codync-shims-"), |mut name, b| {
        let _ = write!(name, "{b:02x}");
        name
    });
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(name)
}

/// Stops every agent a shim keeps (`codync-host uninstall`).
pub async fn stop_all() {
    futures::future::join_all(codync_agent::shim::sockets(&dir()).iter().map(|s| codync_agent::shim::kill(s))).await;
}

#[cfg(test)]
mod tests {
    use super::{program, slice_from, sockets_dir};
    use std::path::Path;

    #[test]
    fn only_a_slice_name_puts_agents_in_a_slice() {
        assert_eq!(slice_from(Some("codync-agents.slice".into())).as_deref(), Some("codync-agents.slice"));
        for ignored in [None, Some(""), Some("codync-agents"), Some("a--b.slice")] {
            assert_eq!(slice_from(ignored.map(Into::into)), None, "{ignored:?}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt as _;
            assert_eq!(slice_from(Some(std::ffi::OsString::from_vec(b"\xffa.slice".to_vec()))), None);
        }
    }

    #[test]
    fn shims_run_one_copy_of_the_latest_build() {
        let root = std::env::temp_dir().join(format!("codync-shim-copy-{}", uuid::Uuid::new_v4()));
        let folder = root.join("shim");
        std::fs::create_dir_all(&root).expect("root");
        let exe = root.join("codync-host");
        std::fs::write(&exe, "one").expect("exe");
        let first = program(&exe, &folder).expect("copied");
        assert_eq!(std::fs::read_to_string(&first).expect("copy"), "one");
        assert_eq!(program(&exe, &folder).expect("again"), first, "the same build is copied once");
        std::fs::write(&exe, "a newer one").expect("exe");
        let second = program(&exe, &folder).expect("copied");
        assert_ne!(second, first);
        let left: Vec<_> = std::fs::read_dir(&folder).expect("folder").flatten().map(|e| e.path()).collect();
        assert_eq!(left, [second], "the copy before it goes");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_data_folder_too_deep_for_a_socket_gets_a_short_one() {
        assert_eq!(sockets_dir(Path::new("/home/a/.codync")), Path::new("/home/a/.codync/shims"));
        let deep = Path::new("/").join("d".repeat(120));
        let short = sockets_dir(&deep);
        assert!(codync_agent::shim::fits(&short), "{}", short.display());
        assert_eq!(short, sockets_dir(&deep), "the same folder each time");
    }
}
