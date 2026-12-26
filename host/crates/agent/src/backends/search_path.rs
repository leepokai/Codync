//! Where harness CLIs are looked up: the login shell's PATH plus the usual install dirs.

use crate::LockExt;
use crate::node;
use crate::shell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static SEARCH_PATH: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// `…/v22.1.0` → `[22, 1, 0]` (unparseable parts count as 0).
fn node_version(dir: &Path) -> Vec<u32> {
    dir.file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect())
        .unwrap_or_default()
}

fn well_known_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else { return vec![] };
    well_known_dirs_for(&home, dirs::data_local_dir().as_deref())
}

fn well_known_dirs_for(home: &Path, data_local: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        ["/opt/homebrew/bin", "/usr/local/bin", "/home/linuxbrew/.linuxbrew/bin", "/usr/bin", "/bin"]
            .iter()
            .map(PathBuf::from)
            .collect();
    if cfg!(windows) {
        // Global npm CLIs (%APPDATA%\npm), and Node itself.
        dirs.extend(dirs::data_dir().map(|d| d.join("npm")));
        dirs.extend(std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join("nodejs")));
        // oh-my-pi's binary install (%LOCALAPPDATA%\omp); a Bun install lands in ~/.bun/bin below.
        dirs.extend(data_local.map(|d| d.join("omp")));
        // Hermes Agent's Windows launchers, including older source installs.
        dirs.extend(data_local.map(|d| d.join("hermes").join("bin")));
        dirs.extend(data_local.map(|d| d.join("hermes").join("hermes-agent").join(".hermes").join("bin")));
    }
    for rel in [
        // Hermes Agent's Unix installer also puts its launcher here.
        ".local/bin",
        ".bun/bin",
        ".cargo/bin",
        ".volta/bin",
        ".asdf/shims",
        ".local/share/mise/shims",
        ".fnm/aliases/default/bin",
        ".local/share/pnpm",
        "Library/pnpm",
        ".npm-global/bin",
        ".opencode/bin",
        // MiniMax Code's installer.
        ".minimax-code/bin",
        ".deno/bin",
        "go/bin",
    ] {
        dirs.push(home.join(rel));
    }
    // Every nvm-installed node, newest first (global npm CLIs live next to node).
    if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        let mut versions: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        // Numeric, not lexicographic: v22.1.0 is newer than v9.11.2.
        versions.sort_by_key(|p| std::cmp::Reverse(node_version(p)));
        dirs.extend(versions.into_iter().map(|p| p.join("bin")));
    }
    dirs
}

/// Folders put ahead of the login shell's PATH: stub CLIs that must win over a real CLI of the same name (the e2e
/// sandbox's stand-in agents, `apps/desktop/tools/dev.mjs --cdp`, and the host tests' stubs).
pub(crate) const PATH_FIRST_VAR: &str = "CODYNC_PATH_FIRST";

/// Whether [`hydrate_path`] read the login shell's PATH.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginPath {
    /// Read; its folders lead the search path.
    Read,
    /// The login shell failed or timed out: only the host's own PATH and the usual folders are searched.
    Unreadable,
}

/// Re-detects the search path and exports it as this process's PATH, so every
/// agent we spawn (and the `npx`/`node` they need) resolves the same way. The login shell's folders
/// come first, in its order, as in a fresh terminal: a service manager's start PATH (launchd's
/// `/usr/bin:/bin:…`) would otherwise put Apple's `java`/`python3` stubs ahead of the user's own.
/// The login shell's other variables reach an agent only when the user imports them into a login profile.
pub fn hydrate_path() -> LoginPath {
    let first = std::env::var(PATH_FIRST_VAR).unwrap_or_default();
    let current = std::env::var("PATH").unwrap_or_default();
    let login = shell::user_path();
    let state = if login.is_some() { LoginPath::Read } else { LoginPath::Unreadable };
    let path =
        search_dirs(&first, login.as_deref().unwrap_or_default(), &current, well_known_dirs(), node::search_dirs());
    if let Ok(joined) = std::env::join_paths(&path) {
        // SAFETY: called at startup and from the single refresh command, before/between spawns.
        unsafe { std::env::set_var("PATH", joined) };
    }
    *SEARCH_PATH.locked() = path;
    super::antigravity::clear_cache();
    state
}

/// The search path: [`PATH_FIRST_VAR`]'s folders, the login shell's PATH, then the host's own, then the usual
/// install folders (existing ones only), then Codync's Node; each folder once.
fn search_dirs(
    first: &str,
    login: &str,
    current: &str,
    well_known: Vec<PathBuf>,
    node: impl IntoIterator<Item = PathBuf>,
) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut path: Vec<PathBuf> = vec![];
    let given = std::env::split_paths(first).chain(std::env::split_paths(login)).chain(std::env::split_paths(current));
    for p in given.chain(well_known) {
        if p.as_os_str().is_empty() || !p.is_dir() {
            continue;
        }
        if seen.insert(p.clone()) {
            path.push(p);
        }
    }
    // Codync's Node last, so the computer's own comes first; listed even before it exists, so
    // adding it (a separate `codync-host node` process) counts without another refresh.
    for p in node {
        if seen.insert(p.clone()) {
            path.push(p);
        }
    }
    path
}

pub fn which(bin: &str) -> Option<PathBuf> {
    let dirs = {
        let cached = SEARCH_PATH.locked();
        if cached.is_empty() {
            std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
        } else {
            cached.clone()
        }
    };
    dirs.into_iter().flat_map(|d| executable_names(bin).map(move |name| d.join(name))).find(|p| is_executable(p))
}

/// `bin` on an explicit `PATH`-style search list.
pub fn which_in(bin: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .flat_map(|d| executable_names(bin).map(move |name| d.join(name)))
        .find(|p| is_executable(p))
}

/// What `bin` can be called on disk: Windows adds the extensions it runs.
fn executable_names(bin: &str) -> impl Iterator<Item = String> + '_ {
    let extensions: &[&str] =
        if cfg!(windows) && Path::new(bin).extension().is_none() { &[".exe", ".cmd", ".bat"] } else { &[""] };
    extensions.iter().map(move |e| format!("{bin}{e}"))
}

pub(super) fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

pub fn on_path(bin: &str) -> bool {
    which(bin).is_some()
}

/// Serializes tests that replace the search path: `cargo test` runs them at once.
#[cfg(any(test, feature = "test-support"))]
static TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(any(test, feature = "test-support"))]
static TEST_OVERRIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn is_test_override() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    {
        TEST_OVERRIDE.load(std::sync::atomic::Ordering::Acquire)
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        false
    }
}

/// Holds the search path on `dir` until dropped, one test at a time.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub struct TestSearchPath {
    _lock: std::sync::MutexGuard<'static, ()>,
}

#[cfg(any(test, feature = "test-support"))]
impl TestSearchPath {
    pub fn set(dir: PathBuf) -> Self {
        let lock = TEST_LOCK.locked();
        super::antigravity::clear_observed_servers();
        TEST_OVERRIDE.store(true, std::sync::atomic::Ordering::Release);
        *SEARCH_PATH.locked() = vec![dir];
        Self { _lock: lock }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for TestSearchPath {
    fn drop(&mut self) {
        SEARCH_PATH.locked().clear();
        TEST_OVERRIDE.store(false, std::sync::atomic::Ordering::Release);
        super::antigravity::clear_observed_servers();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn detects_executables_on_search_path() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("codync-bin-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("fake-harness");
        std::fs::write(&bin, "#!/bin/sh\n").unwrap();
        let _path = TestSearchPath::set(dir.clone());
        assert!(which("fake-harness").is_none(), "not executable yet");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(which("fake-harness"), Some(bin));
    }

    #[test]
    fn the_login_shells_folders_come_before_the_hosts_own() {
        let root = std::env::temp_dir().join(format!("codync-order-{}", uuid::Uuid::new_v4()));
        let [system, jdk, brew, extra, stand_ins] =
            ["system", "jdk", "brew", "extra", "stand-ins"].map(|d| root.join(d));
        for dir in [&system, &jdk, &brew, &extra, &stand_ins] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let join = |dirs: &[&PathBuf]| std::env::join_paths(dirs).unwrap().into_string().unwrap();
        // launchd starts the host on the system folders; the login shell puts the JDK ahead of them.
        let path = search_dirs("", &join(&[&jdk, &brew, &system]), &join(&[&system, &extra]), vec![], vec![]);
        assert_eq!(path, [jdk.clone(), brew.clone(), system.clone(), extra.clone()]);
        // The e2e sandbox's stand-ins lead even the login shell's folders.
        let node = root.join("node-not-yet-installed");
        let path = search_dirs(
            &join(&[&stand_ins]),
            &join(&[&jdk, &brew]),
            &join(&[&system]),
            vec![extra.clone()],
            vec![node.clone()],
        );
        // Codync's Node comes last, listed before it exists.
        assert_eq!(path, [stand_ins, jdk, brew, system, extra, node]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// An installer's own folder is only on the PATH its shell file sets, which a host that couldn't read the login
    /// shell doesn't have.
    #[test]
    fn minimax_codes_install_folder_is_searched_without_the_login_shells_path() {
        let home = std::env::temp_dir().join(format!("codync-minimax-{}", uuid::Uuid::new_v4()));
        let bin = home.join(".minimax-code/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let path = search_dirs("", "", "", well_known_dirs_for(&home, None), vec![]);
        std::fs::remove_dir_all(&home).unwrap();
        assert!(path.contains(&bin));
    }

    #[test]
    fn hermes_install_dirs_are_searched() {
        let root = std::env::temp_dir().join(format!("codync-paths-{}", uuid::Uuid::new_v4()));
        let home = root.join("home");
        let data_local = root.join("local");
        let dirs = well_known_dirs_for(&home, Some(&data_local));
        assert!(dirs.contains(&home.join(".local/bin")));
        if cfg!(windows) {
            assert!(dirs.contains(&data_local.join("hermes").join("bin")));
            assert!(dirs.contains(&data_local.join("hermes").join("hermes-agent").join(".hermes").join("bin")));
        }
    }
}
