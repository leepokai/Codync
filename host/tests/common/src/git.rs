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

/// Makes git wait, when it next compares the files of `checkout` with what it has of them, until `release-git` is in
/// that folder. `repo` is the repository `checkout` is a worktree of, as [`git_repo`] made it.
pub fn hold_git(repo: &Path, checkout: &Path) {
    let info = repo.join(".git/info");
    std::fs::create_dir_all(&info).expect("create the test folder");
    std::fs::write(info.join("attributes"), "README.md filter=hold\n").expect("write the test file");
    // sleep-ok: the poll interval of the loop that waits for the file.
    let clean = "while [ ! -e release-git ]; do sleep 0.05; done; cat";
    let set = git_in(repo).args(["config", "filter.hold.clean", clean]).status().expect("run git");
    assert!(set.success(), "git took the filter");
    // Changed at another time than git knows, the file is read again, through the filter.
    let readme = std::fs::File::options().write(true).open(checkout.join("README.md")).expect("open the test file");
    readme.set_modified(std::time::SystemTime::UNIX_EPOCH).expect("change the test file's time");
}
