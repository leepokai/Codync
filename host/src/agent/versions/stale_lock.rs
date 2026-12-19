//! A git lock left in a bot's own folder by a git that ended halfway (killed, the computer off): git never removes
//! it, so without this no version would be saved there again.

use std::path::Path;
use std::time::{Duration, SystemTime};

/// How old an `index.lock` is before it counts as one a git that ended halfway left behind ([`clear_old_lock`]).
const STALE_LOCK: Duration = Duration::from_mins(10);

/// What an `index.lock` in the folder turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Lock {
    /// Newer than [`STALE_LOCK`]: a git at work there.
    Fresh,
    /// Older, but a git runs on the computer (it may hold it), or it couldn't be removed.
    Stale,
    /// Older, and no git ran: one that ended halfway (killed, the computer off) left it, and it is gone now.
    Cleared,
}

/// Removes `lock` when it is older than [`STALE_LOCK`] and no git runs (`git_runs`): git never removes a lock its
/// ended process left, so without this no version would be saved in the folder again.
pub(super) async fn clear_old_lock(lock: &Path, git_runs: impl Future<Output = bool>) -> Lock {
    let modified = tokio::fs::metadata(lock).await.and_then(|m| m.modified());
    let old = modified.is_ok_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age >= STALE_LOCK));
    if !old {
        return Lock::Fresh;
    }
    if git_runs.await {
        return Lock::Stale;
    }
    match tokio::fs::remove_file(lock).await {
        Ok(()) => Lock::Cleared,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Lock::Cleared,
        Err(e) => {
            tracing::debug!(lock = %lock.display(), error = format!("{e:#}"), "couldn't remove an old git lock");
            Lock::Stale
        }
    }
}

/// Whether a git runs anywhere on this computer, which may hold a lock; unsure counts as running.
pub(super) async fn git_runs() -> bool {
    use codync_agent::process;
    match process::list_processes().await {
        Ok(listed) => listed.iter().any(|p| {
            let name = process::program_name(&p.name);
            name.eq_ignore_ascii_case("git") || name.eq_ignore_ascii_case("git.exe")
        }),
        Err(e) => {
            tracing::debug!(error = format!("{e:#}"), "couldn't list processes");
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_old_lock_no_git_holds_is_removed() {
        let dir = std::env::temp_dir().join(format!("codync-stale-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let lock = dir.join("index.lock");
        std::fs::write(&lock, "").expect("a lock");
        assert_eq!(clear_old_lock(&lock, async { false }).await, Lock::Fresh, "a git may be at work");
        let file = std::fs::File::options().write(true).open(&lock).expect("the lock");
        file.set_modified(SystemTime::now() - STALE_LOCK - Duration::from_secs(1)).expect("an old one");
        assert_eq!(clear_old_lock(&lock, async { true }).await, Lock::Stale, "a running git may still hold it");
        assert!(lock.exists());
        assert_eq!(clear_old_lock(&lock, async { false }).await, Lock::Cleared);
        assert!(!lock.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
