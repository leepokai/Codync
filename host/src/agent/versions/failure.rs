//! Why a save of a bot's own folder failed, in Codync's words, and whether it is told: once per folder, step and cause
//! in a host run (`own_folder_save_failed`).

use super::Stage;
use crate::LockExt as _;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// Whether a save of `dir` failing at `stage` for `reason` is told for the first time since the host started: a
/// folder that can't be saved fails before and after every turn, and once is enough to count it.
pub(super) fn first_time(dir: &Path, stage: Stage, reason: &'static str) -> bool {
    /// A folder, the step its save failed at and why.
    type Cause = (PathBuf, Stage, &'static str);
    static TOLD: LazyLock<Mutex<HashSet<Cause>>> = LazyLock::new(Mutex::default);
    TOLD.locked().insert((dir.to_owned(), stage, reason))
}

/// Why git failed, in words of Codync's own (git's message names files, which stay on the computer). Git says it in
/// English ([`crate::git::command`]).
pub(super) fn reason(error: &str) -> &'static str {
    let error = error.to_lowercase();
    if error.contains("stale lock") {
        "stale_lock"
    } else if error.contains("index.lock") {
        "locked"
    } else if error.contains("merge_head") || error.contains("cherry_pick_head") || error.contains("rebase-") {
        "merging"
    } else if error.contains("dubious ownership") {
        "ownership"
    } else if error.contains("permission denied") || error.contains("insufficient permission") {
        "permission"
    } else if error.contains("filename too long") || error.contains("name too long") {
        "long_path"
    } else if error.contains("short read") || error.contains("invalid argument") || error.contains("invalid path") {
        "unreadable_name"
    } else if error.contains("being used by another process") || error.contains("resource busy") {
        "locked"
    } else if error.contains("does not have a commit checked out") || error.contains("embedded git repository") {
        "nested_repository"
    } else {
        "other"
    }
}

/// Whether `add --ignore-errors` failed only because it skipped files it couldn't read: it went on (exit 1) and could
/// write what it read. Giving up (128), or a repository git can't write to, is a failure of the save.
pub(super) fn skipped_files_only(error: &anyhow::Error) -> bool {
    let went_on = error.downcast_ref::<crate::git::Failed>().is_some_and(|failed| failed.code == Some(1));
    let said = format!("{error:#}");
    went_on && !said.contains("insufficient permission") && !said.contains("failed to insert into database")
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn the_same_failure_is_told_once() {
        let dir = std::env::temp_dir().join(format!("codync-versions-{}", uuid::Uuid::new_v4()));
        assert!(first_time(&dir, Stage::Add, "other"));
        assert!(!first_time(&dir, Stage::Add, "other"), "not again before and after every turn");
        assert!(first_time(&dir, Stage::Busy, "stale_lock"), "another cause is told");
    }

    #[test]
    fn only_skipped_files_let_a_save_with_nothing_new_pass() {
        let failed = |code, said: &str| {
            anyhow::Error::from(crate::git::Failed { command: "add".into(), code, said: said.into() })
        };
        assert!(skipped_files_only(&failed(Some(1), "error: open(\"a\"): Permission denied")));
        assert!(!skipped_files_only(&failed(Some(128), "fatal: adding files failed")), "git gave up");
        let full = "error: insufficient permission for adding an object to repository database .git/objects";
        assert!(!skipped_files_only(&failed(Some(1), full)), "git couldn't write");
        assert!(!skipped_files_only(&anyhow!("Git isn't installed on this computer")));
    }

    #[test]
    fn a_reason_is_a_category_never_git_s_words() {
        assert_eq!(reason("git add failed: error: open(\"a.txt\"): Permission denied"), "permission");
        assert_eq!(reason("error: short read while indexing nul"), "unreadable_name");
        assert_eq!(reason("error: unable to create file x: Filename too long"), "long_path");
        assert_eq!(reason("git is at work there (index.lock, a stale lock)"), "stale_lock");
        assert_eq!(reason("git is at work there (index.lock)"), "locked");
        assert_eq!(reason("fatal: Unable to create '/x/.git/index.lock': File exists."), "locked");
        assert_eq!(reason("git is at work there (MERGE_HEAD)"), "merging");
        assert_eq!(reason("fatal: detected dubious ownership in repository at '/x'"), "ownership");
        assert_eq!(reason("error: 'sub/' does not have a commit checked out"), "nested_repository");
        assert_eq!(reason("something new"), "other");
    }
}
