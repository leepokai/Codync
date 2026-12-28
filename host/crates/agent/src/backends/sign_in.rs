//! Whether each harness is signed in, as its own CLI tells it.

use super::codex_login::{CodexLogin, codex_login};
use super::login_stamp::LoginStamp;
use super::{HARNESSES, Harness, on_path, which};
use crate::LockExt;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};
use tokio::sync::watch;

/// Raised by [`end_checks`] when the host stops: every CLI check still running ends, whatever task started it.
static ENDING: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));
/// How many CLI checks are running, for [`end_checks`] to wait out.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// `CODYNC_AGENT_CHECKS=off`, the tests' disposable hosts: nothing runs the computer's agent CLIs to check on their
/// sign-in or usage, so a test never starts one on the user's own login.
pub fn agent_checks_off() -> bool {
    std::env::var("CODYNC_AGENT_CHECKS").is_ok_and(|value| value == "off")
}

/// How a harness's CLI tells its sign-in.
#[derive(Clone, Copy)]
pub enum SignInCheck {
    /// `<bin> <args>`, judged by exit code and stdout.
    Cli { args: &'static str, ok: fn(bool, &str) -> bool },
    /// Codex's `app-server` ([`codex_login`]).
    Codex,
}

pub(super) fn exit_ok(success: bool, _: &str) -> bool {
    success
}

pub(super) fn claude_signed_in(_: bool, out: &str) -> bool {
    serde_json::from_str::<Value>(out).is_ok_and(|v| v["loggedIn"] == true)
}

pub(super) fn qoder_signed_in(_: bool, out: &str) -> bool {
    serde_json::from_str::<Value>(out).is_ok_and(|v| v["logged_in"] == true)
}

pub(super) fn says_logged_in(_: bool, out: &str) -> bool {
    let out = out.to_lowercase();
    out.contains("logged in") && !out.contains("not logged in")
}

/// Last sign-in check per harness id; missing = can't tell.
static SIGNED_IN: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());

pub fn signed_in(id: &str) -> Option<bool> {
    SIGNED_IN.locked().iter().find(|(h, _)| h == id).map(|(_, ok)| *ok)
}

/// Logins (an agent's own, by the agent's id, or a login profile's, by its id) whose prompt was refused because
/// the agent asked for auth. Their own account check can still say signed in after that (`claude auth status`
/// with a revoked token, `WorkBuddy`'s account).
static PROMPT_REFUSED: Mutex<Vec<Refusal>> = Mutex::new(Vec::new());

struct Refusal {
    id: String,
    /// The login the prompt was refused on.
    login: LoginStamp,
    /// When it was refused.
    at: SystemTime,
    /// A check said signed in since, and was shown as signed out.
    overruled: bool,
}

impl Refusal {
    /// Whether it still overrules `probe`, with the login saved as `now`. A check that says signed out settles it, so a
    /// later "signed in" is a new login; so does another login saved since, one done in a terminal outside Codync
    /// (#1635). A login kept elsewhere is a new one only if it was saved after the refusal: a restarted host notes the
    /// refusal before its vault is open, so before it knows the folder saved for the agent.
    fn stands(&mut self, probe: Option<bool>, now: &LoginStamp) -> bool {
        if self.login.elsewhere(now) {
            if now.saved_since(self.at) {
                return false;
            }
            self.login = now.clone();
        }
        if probe == Some(false) || self.login.differs_from(now) {
            return false;
        }
        self.overruled |= probe == Some(true);
        true
    }
}

/// The latest prompt for `id` was refused for auth. Stands until a prompt succeeds, a sign-in finishes in Codync (a
/// setup terminal, the browser, saved keys), or one done outside shows ([`apply_prompt_refusal`]).
/// `env`: what its agent starts with, which can move its login.
pub fn note_prompt_refused(id: &str, env: &[(String, String)]) {
    note_prompt_refused_at(id, env, SystemTime::now());
}

/// [`note_prompt_refused`] for a prompt refused `at`, before the host's last start.
pub fn note_prompt_refused_at(id: &str, env: &[(String, String)], at: SystemTime) {
    let login = LoginStamp::start(id, env);
    let mut refused = PROMPT_REFUSED.locked();
    refused.retain(|known| known.id != id);
    refused.push(Refusal { id: id.to_owned(), login, at, overruled: false });
}

/// `id`'s refusal is over. Whether a check had said signed in meanwhile and was shown as signed out.
pub fn clear_prompt_refused(id: &str) -> bool {
    let mut refused = PROMPT_REFUSED.locked();
    let at = refused.iter().position(|known| known.id == id);
    at.is_some_and(|at| refused.remove(at).overruled)
}

/// An account check that says signed in loses to a prompt refused for auth on that same login. `env` as in
/// [`note_prompt_refused`]; `probe` is what the agent itself said, never a remembered answer.
pub async fn apply_prompt_refusal(id: &str, probe: Option<bool>, env: &[(String, String)]) -> Option<bool> {
    if !PROMPT_REFUSED.locked().iter().any(|known| known.id == id) {
        return probe;
    }
    let now = LoginStamp::read(id, env).await;
    let mut refused = PROMPT_REFUSED.locked();
    let Some(at) = refused.iter().position(|known| known.id == id) else { return probe };
    if refused[at].stands(probe, &now) {
        return probe.map(|_| false);
    }
    refused.remove(at);
    probe
}

/// Records what a check found (`None`: can't tell).
pub fn set_signed_in(id: &str, state: Option<bool>) {
    let mut map = SIGNED_IN.locked();
    map.retain(|(h, _)| h != id);
    if let Some(ok) = state {
        map.push((id.to_owned(), ok));
    }
}

/// Re-checks every installed harness that can report its sign-in state, each with the environment `env_of` its agent
/// (`None`: it has one that can't be read now).
pub async fn refresh_sign_in(env_of: impl Fn(&str) -> Option<Vec<(String, String)>>) {
    let installed = HARNESSES.iter().filter(|h| h.signed_in.is_some() && h.bins.iter().any(|b| on_path(b)));
    let checks = installed.map(|h| {
        let env = env_of(h.id);
        async move {
            // Its login may be in a folder or key of that environment, so a check without it can't tell signed out.
            let sees_login = env.is_some();
            let env = env.unwrap_or_default();
            let probe = cli_signed_in(h, &env).await.filter(|ok| *ok || sees_login);
            (h.id, apply_prompt_refusal(h.id, probe, &env).await)
        }
    });
    for (id, ok) in futures::future::join_all(checks).await {
        set_signed_in(id, ok);
    }
}

/// What `h`'s own CLI says about its sign-in, run with `env` (the keys its agent gets, so both
/// judge the same login). `None`: it has no such check, isn't installed or didn't answer.
pub async fn cli_signed_in(h: &Harness, env: &[(String, String)]) -> Option<bool> {
    match h.signed_in? {
        SignInCheck::Cli { args, ok } => {
            let out = run_cli(h, args, env).await?;
            Some(ok(out.status.success(), &String::from_utf8_lossy(&out.stdout)))
        }
        SignInCheck::Codex => {
            let bin = h.bins.iter().find_map(|b| which(b))?;
            guarded(codex_login(&bin, env)).await?.map(CodexLogin::signed_in)
        }
    }
}

/// Runs `h`'s own CLI with `args` and `env`. `None`: it isn't installed, didn't answer in time, or the tests
/// turned the agents' CLIs off.
pub async fn run_cli(h: &Harness, args: &str, env: &[(String, String)]) -> Option<std::process::Output> {
    run_cli_within(h, args, env, Duration::from_secs(15)).await
}

/// [`run_cli`] with `timeout` instead of 15 s, for a command that talks to servers (`claude mcp list`).
pub async fn run_cli_within(
    h: &Harness,
    args: &str,
    env: &[(String, String)],
    timeout: Duration,
) -> Option<std::process::Output> {
    let bin = h.bins.iter().find_map(|b| which(b))?;
    let mut command = tokio::process::Command::new(bin);
    crate::shell::apply_env(command.as_std_mut(), env);
    command
        .args(args.split_whitespace())
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    // tokio's `output()` starts the CLI as soon as it's called, so it's called only once `guarded` lets the check run.
    // Dropping its future kills the CLI (`kill_on_drop`): at the timeout, or when the host stops.
    let run = async move { tokio::time::timeout(timeout, command.output()).await };
    match guarded(run).await? {
        Ok(Ok(out)) => Some(out),
        Ok(Err(e)) => {
            tracing::info!(backend = h.id, args, error = format!("{e:#}"), "the agent's CLI didn't run");
            None
        }
        Err(_) => None,
    }
}

/// Runs a check on an agent's CLI, counted for [`end_checks`], which ends it. `None`: the tests turned the agents'
/// CLIs off, or the host is stopping.
async fn guarded<T>(check: impl Future<Output = T>) -> Option<T> {
    if agent_checks_off() {
        return None;
    }
    let mut ending = ENDING.subscribe();
    if *ending.borrow() {
        return None;
    }
    let _running = Running::new();
    tokio::select! {
        done = check => Some(done),
        _ = ending.wait_for(|ending| *ending) => None,
    }
}

/// Ends every CLI check still running ([`run_cli`]), the ones an API call started too, and waits up to `within` for
/// them to go: the host leaves with `process::exit`, which never drops a task's child process.
pub async fn end_checks(within: Duration) {
    ENDING.send_replace(true);
    let deadline = tokio::time::Instant::now() + within;
    while RUNNING.load(Ordering::Acquire) > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// One running CLI check, counted in [`RUNNING`] while it lives.
struct Running;

impl Running {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_refused_prompt_outranks_an_account_that_still_looks_signed_in() {
        let id = "workbuddy";
        clear_prompt_refused(id);
        assert_eq!(apply_prompt_refusal(id, Some(true), &[]).await, Some(true));
        note_prompt_refused(id, &[]);
        assert_eq!(
            apply_prompt_refusal(id, Some(true), &[]).await,
            Some(false),
            "an account object is not a working login"
        );
        assert_eq!(apply_prompt_refusal(id, None, &[]).await, None);
        assert!(clear_prompt_refused(id), "the check it overruled is told");
        assert_eq!(apply_prompt_refusal(id, Some(true), &[]).await, Some(true));
    }

    #[tokio::test]
    async fn a_revoked_claude_login_is_not_signed_in() {
        let id = "claude";
        clear_prompt_refused(id);
        note_prompt_refused(id, &[]);
        assert_eq!(
            apply_prompt_refusal(id, Some(true), &[]).await,
            Some(false),
            "`claude auth status` doesn't see a revoked token"
        );
        assert_eq!(apply_prompt_refusal(id, None, &[]).await, None);
        clear_prompt_refused(id);
        assert_eq!(apply_prompt_refusal(id, Some(true), &[]).await, Some(true), "a finished sign-in counts again");
    }

    #[tokio::test]
    async fn a_sign_in_outside_codync_after_the_agent_read_signed_out_counts() {
        let id = "a login profile";
        note_prompt_refused(id, &[]);
        assert_eq!(apply_prompt_refusal(id, Some(false), &[]).await, Some(false));
        assert_eq!(apply_prompt_refusal(id, Some(true), &[]).await, Some(true));
        assert!(!clear_prompt_refused(id));
    }

    #[test]
    fn a_login_saved_after_the_refusal_counts_and_the_refused_one_does_not() {
        let dir = std::env::temp_dir().join(format!("codync-login-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = [dir.join("credentials.json")];
        let refused = |login| Refusal { id: "claude".into(), login, at: SystemTime::now(), overruled: false };

        // Signed out when the prompt was refused, then `claude auth login` in a terminal.
        let mut signed_out = refused(LoginStamp::of_files(&file));
        std::fs::write(&file[0], "a login").unwrap();
        assert!(!signed_out.stands(Some(true), &LoginStamp::of_files(&file)));

        // A revoked token: the same login still reads signed out, another one counts.
        let mut revoked = refused(LoginStamp::of_files(&file));
        assert!(revoked.stands(Some(true), &LoginStamp::of_files(&file)));
        std::fs::write(&file[0], "another login").unwrap();
        assert!(!revoked.stands(Some(true), &LoginStamp::of_files(&file)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_refusal_noted_before_the_agents_folder_was_known_stands_until_a_login_is_saved_there() {
        let dir = std::env::temp_dir().join(format!("codync-login-folder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = [dir.join("credentials.json")];
        std::fs::write(&file[0], "a revoked login").unwrap();
        let saved = std::fs::metadata(&file[0]).unwrap().modified().unwrap();
        let refused = |at| {
            let login = LoginStamp::of_files(&[dir.join("the-usual-folder.json")]);
            Refusal { id: "claude".into(), login, at, overruled: false }
        };
        let mut before = refused(saved - Duration::from_secs(1));
        assert!(!before.stands(Some(true), &LoginStamp::of_files(&file)), "saved there since it was refused");
        let mut refusal = refused(saved + Duration::from_secs(1));
        assert!(refusal.stands(Some(true), &LoginStamp::of_files(&file)));
        assert!(refusal.stands(Some(true), &LoginStamp::of_files(&file)));
        std::fs::write(&file[0], "a login that works").unwrap();
        assert!(!refusal.stands(Some(true), &LoginStamp::of_files(&file)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
