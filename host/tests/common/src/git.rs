//! Git repositories for the end-to-end tests.

use std::path::Path;

/// git in `dir` alone: a pre-commit hook running these tests sets `GIT_DIR` and `GIT_INDEX_FILE` for the commit
/// being made, which would point every git here at the repository under test's own checkout. The host's own
/// (`host/src/git.rs` `command`) clears the same; these tests can't reach it.
pub fn git_in(dir: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    for (key, _) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with("GIT_")) {
        cmd.env_remove(key);
    }
    cmd.current_dir(dir);
    cmd
}

/// Makes `dir` a git repository with one commit, where the fixture's own files are ignored. False where git isn't
/// installed.
pub fn git_repo(dir: &Path) -> bool {
    std::fs::write(dir.join(".gitignore"), "*.jsonl\nrelease-*\n").expect("write the test file");
    std::fs::write(dir.join("README.md"), "# Repo\n").expect("write the test file");
    let git = |args: &[&str]| git_in(dir).args(args).output().is_ok_and(|out| out.status.success());
    git(&["init", "-q"])
        && git(&["add", "."])
        && git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "first"])
}
