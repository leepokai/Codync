//! Running git for the host: one way to find it and to start it, with nothing inherited that could point it at
//! another repository, and never through a shell.

use crate::LockExt as _;
use anyhow::{Context as _, Result, anyhow};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// git, where running it can't open macOS's "install the command line tools" prompt.
pub async fn program() -> Option<PathBuf> {
    tokio::task::spawn_blocking(blocking_program).await.ok().flatten()
}

/// [`program`], on a thread that may block.
pub fn blocking_program() -> Option<PathBuf> {
    let git = codync_agent::backends::which("git")?;
    if cfg!(target_os = "macos") && git == Path::new("/usr/bin/git") {
        let tools = std::process::Command::new("/usr/bin/xcode-select").arg("-p").output().ok()?;
        if !tools.status.success() {
            return None;
        }
    }
    Some(git)
}

/// How long an answer of [`installed`] stands before git is looked for again.
const INSTALLED_FOR: Duration = Duration::from_mins(5);

/// Whether the host can run git (`bot.gitInstalled`), without waiting for the look: the last answer, looked up
/// again in the background once it is older than [`INSTALLED_FOR`]. Before the first look ends it says yes, as a
/// host without the field does.
pub fn installed() -> bool {
    /// The last answer, and when the last look started.
    static KNOWN: Mutex<(bool, Option<Instant>)> = Mutex::new((true, None));
    let mut known = KNOWN.locked();
    if known.1.is_none_or(|at| at.elapsed() > INSTALLED_FOR)
        && let Ok(runtime) = tokio::runtime::Handle::try_current()
    {
        known.1 = Some(Instant::now());
        runtime.spawn(async {
            let found = program().await.is_some();
            KNOWN.locked().0 = found;
        });
    }
    known.0
}

/// No hooks: the host's git never runs a program from the repository (an agent, sandboxed or not, can write
/// `.git/hooks` or name another hooks folder in `.git/config`).
pub const NO_HOOKS: &str = if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" };
/// Every git the host runs: [`NO_HOOKS`], and no fsmonitor (a program `.git/config` may name).
pub const SAFE: [&str; 4] = ["-c", NO_HOOKS, "-c", "core.fsmonitor=false"];

/// `git` in `dir`, its arguments still to give ([`SAFE`] already given).
pub fn command(git: &Path, dir: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(git);
    cmd.args(SAFE);
    for key in inherited() {
        cmd.env_remove(key);
    }
    // Never a prompt: nobody is there to answer one.
    cmd.current_dir(dir).envs(QUIET).stdin(std::process::Stdio::null()).kill_on_drop(true);
    cmd
}

/// What every git the host runs gets in its environment: no prompt (nobody is there to answer one), and its messages
/// in English, whatever the computer's language, so the host can tell its failures apart.
const QUIET: [(&str, &str); 2] = [("GIT_TERMINAL_PROMPT", "0"), ("LC_ALL", "C")];

/// [`command`] for blocking work (off the async workers, `spawn_blocking`): `git` from `PATH` in `dir`.
pub fn blocking_command(dir: &Path) -> std::process::Command {
    let mut cmd = blocking_reader(dir);
    cmd.args(["-c", NO_HOOKS]);
    cmd
}

/// [`blocking_command`] that still sees the hooks folder the repository's config names, for reading that config
/// (`git config`, `git rev-parse`, which start no hook); never for a command that could run a hook.
pub fn blocking_reader(dir: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    cmd.args(["-c", "core.fsmonitor=false"]);
    for key in inherited() {
        cmd.env_remove(key);
    }
    cmd.current_dir(dir).envs(QUIET).stdin(std::process::Stdio::null());
    cmd
}

/// The `GIT_*` variables this process inherited: git is run on a folder only, and a `GIT_DIR`, `GIT_INDEX_FILE`…
/// from a git hook (say) would point it at another repository.
fn inherited() -> Vec<std::ffi::OsString> {
    std::env::vars_os().map(|(k, _)| k).filter(|k| k.to_string_lossy().starts_with("GIT_")).collect()
}

/// Runs `git <args>` in `dir` and gives what it printed, trimmed. An error when git isn't there, takes longer
/// than `limit` (it is stopped) or fails, with what it said.
pub async fn run(dir: &Path, args: &[&str], limit: Duration) -> Result<String> {
    tokio::time::timeout(limit, output(dir, args, true))
        .await
        .map_err(|_| anyhow!("git {} took too long", args.first().copied().unwrap_or_default()))?
}

/// The path `git rev-parse <args>` names (`--git-common-dir`, `--git-path <name>`), as [`run`] in `dir`, made
/// absolute: git prints it relative to `dir` in a repository's own checkout and absolute in a linked worktree.
/// Not with `--path-format=absolute`: Git before 2.31 prints that flag back as part of the path.
pub async fn rev_parse_path(dir: &Path, args: &[&str], limit: Duration) -> Result<PathBuf> {
    let path = run(dir, &[&["rev-parse"], args].concat(), limit).await?;
    Ok(dir.join(path))
}

/// As [`run`], with no time limit, and never stopped, not even when the host stops: for git whose stop would leave
/// its lock behind (`agent::versions`). What git printed is given as it is, untrimmed: a `-z` list's names may start
/// or end with a space.
pub async fn run_to_end(dir: &Path, args: &[&str]) -> Result<String> {
    raw(dir, args, false).await
}

async fn output(dir: &Path, args: &[&str], stoppable: bool) -> Result<String> {
    Ok(raw(dir, args, stoppable).await?.trim().to_owned())
}

async fn raw(dir: &Path, args: &[&str], stoppable: bool) -> Result<String> {
    let git = program().await.ok_or_else(|| anyhow!("Git isn't installed on this computer"))?;
    let out = command(&git, dir).kill_on_drop(stoppable).args(args).output().await.context("starting git")?;
    if !out.status.success() {
        return Err(Failed {
            command: args.first().copied().unwrap_or_default().to_owned(),
            code: out.status.code(),
            said: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        }
        .into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A git that ran and failed: its exit code tells a command that went on past some files (1) from one that gave up
/// (128).
#[derive(Debug)]
pub struct Failed {
    pub command: String,
    /// None when a signal ended it.
    pub code: Option<i32>,
    /// What it printed on stderr.
    pub said: String,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "git {} failed: {}", self.command, self.said)
    }
}

impl std::error::Error for Failed {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_speaks_english_and_never_prompts() {
        let cmd = command(Path::new("git"), Path::new("."));
        let envs: Vec<_> = cmd.as_std().get_envs().filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?))).collect();
        assert!(envs.contains(&("LC_ALL", "C")) && envs.contains(&("GIT_TERMINAL_PROMPT", "0")), "{envs:?}");
        let reader = blocking_reader(Path::new("."));
        assert!(reader.get_envs().any(|(k, v)| k == "LC_ALL" && v.is_some_and(|v| v == "C")));
    }
}
