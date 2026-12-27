//! What a sandboxed process tree may touch.

use std::path::{Path, PathBuf};

use crate::env::EnvFilter;

/// Whether the process tree may use the network.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Network {
    /// Unrestricted.
    #[default]
    On,
    /// No connections in or out (Linux 6.7+ blocks TCP only, see [`crate::probe`]).
    Off,
    /// Connections out only to these TCP ports of this computer (127.0.0.1), where the caller runs a proxy; no UDP and
    /// no name lookups. Where the kernel can't tell them from the rest ([`crate::ports_gap`]) a tree doesn't start.
    /// Under bubblewrap only [`crate::exec`] sets them up, through [`crate::enter_relay`]; the tree has a loopback of its
    /// own there, so what it listens on isn't reached from outside.
    Ports(Vec<u16>),
}

/// The rules for one process tree. Everything is readable unless hidden; nothing is writable unless listed.
///
/// Precedence, strongest first: `locked` (never written, even inside a writable root, even if it doesn't exist
/// yet), `writable` and `readable` (reopen a path inside a hidden one), `hidden` (not read), then the defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Policy {
    /// Folders (or files) the tree may create, change and delete in.
    pub writable: Vec<PathBuf>,
    /// Paths that stay read-only even inside a writable root, whether or not they exist yet. One that is a symlink
    /// is locked both where it points and, but on Windows, as the link itself, which can't be replaced.
    pub locked: Vec<PathBuf>,
    /// Paths the tree can't read (nor write).
    pub hidden: Vec<PathBuf>,
    /// Paths inside a hidden one that stay readable.
    pub readable: Vec<PathBuf>,
    pub network: Network,
    /// Environment variables dropped before the tree starts.
    pub env: EnvFilter,
    /// Keeps the OS keyring in reach for a tree whose sign-in is in it. Only Linux under bubblewrap hides it (with the
    /// session bus): there the tree gets the session's secret store and nothing else on the bus, through
    /// `xdg-dbus-proxy`, which only [`crate::exec`] runs ([`crate::wrap`] refuses it there); [`crate::keyring_gap`]
    /// says when that can't run. Where no proxy runs (Landlock; bubblewrap with no runtime folder) the tree reaches the
    /// bus as it is, at an abstract address too.
    pub keyring: bool,
}

impl Policy {
    /// A policy that writes nothing but the per-user temporary folders and the terminal devices.
    pub fn read_only() -> Self {
        let mut policy = Self::default();
        policy.writable.extend(temp_folders());
        policy
    }

    /// Adds a writable root.
    #[must_use]
    pub fn write(mut self, path: impl Into<PathBuf>) -> Self {
        self.writable.push(path.into());
        self
    }

    /// Adds a locked path.
    #[must_use]
    pub fn lock(mut self, path: impl Into<PathBuf>) -> Self {
        self.locked.push(path.into());
        self
    }

    /// Adds a hidden path.
    #[must_use]
    pub fn hide(mut self, path: impl Into<PathBuf>) -> Self {
        self.hidden.push(path.into());
        self
    }

    /// Keeps a path inside a hidden one readable.
    #[must_use]
    pub fn reveal(mut self, path: impl Into<PathBuf>) -> Self {
        self.readable.push(path.into());
        self
    }

    #[must_use]
    pub fn network(mut self, network: Network) -> Self {
        self.network = network;
        self
    }

    /// Whether the tree may read `path` (symlinks resolved), by the most specific of `readable`, `writable` and
    /// `hidden` that holds it; for a trusted program outside acting on a path the tree named.
    pub fn reads(&self, path: &Path) -> bool {
        let Ok(path) = resolve(path) else { return false };
        let Ok(policy) = self.resolved() else { return false };
        let open = policy.readable.iter().chain(&policy.writable).map(|p| (p, true));
        let rules = open.chain(policy.hidden.iter().map(|p| (p, false)));
        rules
            .filter(|(rule, _)| path.starts_with(rule))
            .max_by_key(|(rule, _)| rule.components().count())
            .is_none_or(|(_, readable)| readable)
    }

    /// Whether the tree may change `path` (symlinks resolved): inside a writable root, not locked, and not hidden; for
    /// a trusted program outside acting on a path the tree named.
    pub fn writes(&self, path: &Path) -> bool {
        let Ok(real) = resolve(path) else { return false };
        let Ok(policy) = self.resolved() else { return false };
        policy.writable.iter().any(|root| real.starts_with(root))
            && !policy.locked.iter().any(|lock| is_in(&real, lock))
            && self.reads(path)
    }

    /// The policy with every path absolute and symlinks resolved, as the kernel sees them
    /// (`/tmp` is `/private/tmp` on macOS). A path that doesn't exist yet keeps its missing tail.
    pub(crate) fn resolved(&self) -> Result<Self, crate::Error> {
        let all = |paths: &[PathBuf]| paths.iter().map(|p| resolve(p)).collect::<Result<Vec<_>, _>>();
        let host = HOST_HIDDEN.iter().map(PathBuf::from).filter(|p| p.exists());
        Ok(Self {
            writable: dedup(all(&self.writable)?),
            locked: dedup(all(&self.locked)?.into_iter().chain(links(&self.locked)?).collect()),
            hidden: dedup(all(&self.hidden)?.into_iter().chain(host).collect()),
            readable: dedup(all(&self.readable)?),
            network: self.network.clone(),
            env: self.env.clone(),
            keyring: self.keyring,
        })
    }
}

/// Hidden from every tree, where they exist: under WSL2, its bridge to Windows (`/run/WSL`, the sockets through which
/// a Linux program starts a Windows one, outside any sandbox) and `WSLg`'s second view of the whole distribution
/// (`/mnt/wslg/distro`, where every hidden path would be readable again), as Codex hides them.
const HOST_HIDDEN: &[&str] = if cfg!(target_os = "linux") { &["/run/WSL", "/mnt/wslg/distro"] } else { &[] };

/// The per-user temporary folders every process expects to write: `$TMPDIR` (`%TEMP%` on Windows), `/tmp`, and on
/// macOS the user's `/var/folders/…` parent (it holds the user's cache folder `C` next to `T`).
pub fn temp_folders() -> Vec<PathBuf> {
    let mut folders = vec![std::env::temp_dir()];
    if cfg!(unix) {
        folders.push(PathBuf::from("/tmp"));
    }
    if cfg!(target_os = "macos")
        && let Ok(temp) = std::env::temp_dir().canonicalize()
        && temp.starts_with("/private/var/folders")
        && let Some(parent) = temp.parent()
    {
        folders.push(parent.to_path_buf());
    }
    if cfg!(target_os = "linux") {
        folders.push(PathBuf::from("/var/tmp"));
    }
    folders
}

/// Those of `paths` that are symlinks, each as the link itself: its folder resolved, its own name kept. None on
/// Windows, where a link can't be put back ([`crate::Snapshot`] refuses one), so locking it would stop the start.
fn links(paths: &[PathBuf]) -> Result<Vec<PathBuf>, crate::Error> {
    if cfg!(windows) {
        return Ok(Vec::new());
    }
    paths
        .iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()))
        .filter_map(|path| Some((path.parent()?, path.file_name()?)))
        .map(|(above, name)| Ok(resolve(above)?.join(name)))
        .collect()
}

/// Whether `path` is `folder` or in it, whatever the case where file systems ignore it: a locked file that doesn't
/// exist yet has no spelling on disk to compare with.
fn is_in(path: &Path, folder: &Path) -> bool {
    if !cfg!(any(target_os = "macos", windows)) {
        return path.starts_with(folder);
    }
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(folder))
}

/// `path` made absolute with symlinks resolved; the part that doesn't exist yet is appended unchanged.
pub(crate) fn resolve(path: &Path) -> Result<PathBuf, crate::Error> {
    if !path.is_absolute() {
        return Err(crate::Error::RelativePath(path.to_path_buf()));
    }
    let mut existing = path.to_path_buf();
    let mut missing = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = plain(real);
            out.extend(missing.iter().rev());
            return Ok(out);
        }
        let Some(name) = existing.file_name().map(ToOwned::to_owned) else { return Ok(path.to_path_buf()) };
        missing.push(name);
        if !existing.pop() {
            return Ok(path.to_path_buf());
        }
    }
}

/// Windows' `canonicalize` answers with a verbatim `\\?\` path; the rules use the plain spelling every program
/// opens (`C:\…`, `\\server\share\…`).
#[cfg(windows)]
fn plain(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else { return path };
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

#[cfg(not(windows))]
fn plain(path: PathBuf) -> PathBuf {
    path
}

fn dedup(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths.dedup();
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolving_a_missing_path_keeps_its_tail_under_the_real_parent() {
        let tmp = plain(std::env::temp_dir().canonicalize().unwrap());
        let missing = std::env::temp_dir().join("codync-sandbox-missing-a/b/settings.json");
        assert_eq!(resolve(&missing).unwrap(), tmp.join("codync-sandbox-missing-a/b/settings.json"));
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_paths_become_plain() {
        assert_eq!(plain(PathBuf::from(r"\\?\C:\Users\me")), PathBuf::from(r"C:\Users\me"));
        assert_eq!(plain(PathBuf::from(r"\\?\UNC\server\share\a")), PathBuf::from(r"\\server\share\a"));
        assert_eq!(plain(PathBuf::from(r"\\?\Volume{x}\a")), PathBuf::from(r"\\?\Volume{x}\a"));
    }

    #[cfg(unix)]
    #[test]
    fn the_most_specific_rule_says_what_reads() {
        let policy = Policy::default().hide("/codync-x").reveal("/codync-x/node").write("/codync-x/bots/a");
        assert!(!policy.reads(Path::new("/codync-x/token")));
        assert!(policy.reads(Path::new("/codync-x/node/bin/node")));
        assert!(policy.reads(Path::new("/codync-x/bots/a/notes.md")));
        assert!(policy.reads(Path::new("/usr/bin/true")));
        assert!(!policy.reads(Path::new("relative")));
    }

    #[test]
    fn relative_paths_are_refused() {
        assert!(matches!(resolve(Path::new("a/b")), Err(crate::Error::RelativePath(_))));
    }

    #[test]
    fn only_an_open_path_that_is_neither_locked_nor_hidden_can_be_changed() {
        // Absolute on every system.
        let at = |path: &str| std::env::temp_dir().join("codync-x").join(path);
        let policy = Policy::default().write(at("app")).lock(at("app/.envrc")).hide(at("app/keys"));
        assert!(policy.writes(&at("app/src/main.rs")));
        for closed in ["other", "app2", "app/.envrc", "app/keys/a"] {
            assert!(!policy.writes(&at(closed)), "{closed}");
        }
        assert!(!policy.writes(Path::new("app/a")), "relative");
        let other_case = policy.writes(&at("app/.ENVRC"));
        assert_eq!(other_case, !cfg!(any(target_os = "macos", windows)), "the same file where case is ignored");
    }

    #[test]
    fn read_only_writes_only_temp_folders() {
        let policy = Policy::read_only();
        assert!(policy.writable.contains(&std::env::temp_dir()));
        assert_eq!(policy.writable.contains(&PathBuf::from("/tmp")), cfg!(unix));
        assert!(policy.locked.is_empty() && policy.hidden.is_empty());
    }
}
