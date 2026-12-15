//! A private `HOME` for one login's `agy usage`: copies of only that login's CLI token files.

use std::io;
use std::path::{Path, PathBuf};

const CLI_TOKEN_FILES: [&str; 2] = ["antigravity-oauth-token", "jetski-cli-oauth-token"];

/// Isolated `HOME` holding only the target slot's `agy` file tokens in `.gemini/antigravity-cli`. `agy usage` has
/// no `--gemini-dir`, and with only `GEMINI_HOME` set it still reads the OS keychain's default login (agy 1.5.27),
/// so a profile would get the default login's numbers. The copies live in the host's own data folder (private,
/// unlike the shared temp folder) and are removed when the reading ends; a host killed meanwhile leaves them for
/// [`sweep_once`] to remove at the next start's first reading.
pub(super) struct UsageHome {
    pub(super) root: PathBuf,
}

impl Drop for UsageHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn is_own_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

fn is_own_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

impl UsageHome {
    /// `Ok(None)`: the slot has no CLI token file (anymore).
    pub(super) fn from_slot(slot: &Path) -> io::Result<Option<Self>> {
        let home = Self { root: new_usage_dir(&base())? };
        let cli_dir = home.root.join(".gemini/antigravity-cli");
        create_private_dir(&home.root.join(".gemini"))?;
        create_private_dir(&cli_dir)?;

        let mut copied = copy_cli_tokens(&slot.join("antigravity-acp"), &cli_dir)?;
        let alt = slot.join("antigravity-cli");
        if !copied && is_own_dir(&alt) {
            copied = copy_cli_tokens(&alt, &cli_dir)?;
        }
        Ok(copied.then_some(home))
    }
}

fn copy_cli_tokens(src_dir: &Path, dst_dir: &Path) -> io::Result<bool> {
    let mut copied = false;
    for file in CLI_TOKEN_FILES {
        let src = src_dir.join(file);
        if is_own_file(&src) {
            copy_private_file(&src, &dst_dir.join(file))?;
            copied = true;
        }
    }
    Ok(copied)
}

fn base() -> PathBuf {
    crate::setup::get().data_dir.join("agy-usage")
}

/// Removes the token copies an earlier host left when it was killed during a reading, once per process. Every
/// reading calls it first, so it runs before this process makes a folder of its own.
pub(super) async fn sweep_once() {
    static SWEPT: std::sync::Once = std::sync::Once::new();
    if SWEPT.is_completed() {
        return;
    }
    let _ = tokio::task::spawn_blocking(|| SWEPT.call_once(|| sweep(&base()))).await;
}

fn sweep(base: &Path) {
    if let Err(e) = std::fs::remove_dir_all(base)
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(error = format!("{e:#}"), "couldn't sweep earlier Antigravity usage folders");
    }
}

/// A new private folder under `base`.
fn new_usage_dir(base: &Path) -> io::Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(parent) = base.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Err(e) = create_private_dir(base)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..16 {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let candidate = base.join(format!("{}-{n}", std::process::id()));
        match create_private_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new().mode(0o700).create(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(path)
    }
}

fn copy_private_file(src: &Path, dst: &Path) -> io::Result<()> {
    let mut input = std::fs::File::open(src)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut output = opts.open(dst)?;
    io::copy(&mut input, &mut output)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dst, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::TempDir;
    use super::*;

    #[tokio::test]
    async fn usage_home_isolates_cli_tokens_with_private_permissions_and_cleans_up() {
        // A first reading elsewhere in the tests would sweep the folder made here.
        sweep_once().await;
        let slot = TempDir::new("codync-agy-slot");
        let acp_dir = slot.join("antigravity-acp");
        std::fs::create_dir_all(&acp_dir).unwrap();
        std::fs::write(acp_dir.join("antigravity-oauth-token"), "oauth-secret-a").unwrap();
        std::fs::write(acp_dir.join("jetski-cli-oauth-token"), "jetski-secret-b").unwrap();
        std::fs::write(acp_dir.join("acp_token.json"), "{}").unwrap();

        let home = UsageHome::from_slot(&slot).unwrap().expect("usage home created");
        let root = home.root.clone();
        let cli_dir = root.join(".gemini/antigravity-cli");
        assert_eq!(std::fs::read_to_string(cli_dir.join("antigravity-oauth-token")).unwrap(), "oauth-secret-a");
        assert_eq!(std::fs::read_to_string(cli_dir.join("jetski-cli-oauth-token")).unwrap(), "jetski-secret-b");
        assert!(!cli_dir.join("acp_token.json").exists(), "legacy .par file is not copied");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = std::fs::metadata(&cli_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            for file in CLI_TOKEN_FILES {
                let mode = std::fs::metadata(cli_dir.join(file)).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
        }

        drop(home);
        assert!(!root.exists(), "temp UsageHome must be removed on Drop");

        let legacy_only = TempDir::new("codync-agy-legacy-slot");
        std::fs::create_dir_all(legacy_only.join("antigravity-acp")).unwrap();
        std::fs::write(legacy_only.join("antigravity-acp/acp_token.json"), "{}").unwrap();
        assert!(UsageHome::from_slot(&legacy_only).unwrap().is_none());

        #[cfg(unix)]
        {
            let default_dir = TempDir::new("codync-agy-default-cli");
            std::fs::write(default_dir.join("antigravity-oauth-token"), "default-secret").unwrap();
            let linked_slot = TempDir::new("codync-agy-linked-slot");
            std::os::unix::fs::symlink(&*default_dir, linked_slot.join("antigravity-cli")).unwrap();
            assert!(
                UsageHome::from_slot(&linked_slot).unwrap().is_none(),
                "a symlinked antigravity-cli must never leak the default user's token"
            );
        }
    }

    #[test]
    fn a_sweep_removes_token_copies_a_killed_host_left() {
        let data = TempDir::new("codync-agy-sweep");
        let base = data.join("agy-usage");
        let stale = base.join("123-0/.gemini/antigravity-cli");
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(stale.join("antigravity-oauth-token"), "left behind").unwrap();
        sweep(&base);
        assert!(!base.exists(), "the stale token copy is gone");
        sweep(&base);
    }
}
