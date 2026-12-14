//! Bots' agents in the OS sandbox (`codync-sandbox`, [Codync sandbox](../../../docs/plans/codync-sandbox.md)): which
//! profile a session runs under, the policy it becomes, and the command line that applies it.
//!
//! The agent's command line gets `codync-host sandbox-run <policy> --` in front ([`wrap_command`]): that helper
//! applies the policy to itself and runs the agent, so it works through the shim unchanged and `codync-agent` needs
//! no sandbox of its own.

mod policy;
mod run;
mod token;

use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, bail};
use codync_sandbox::{Policy, Snapshot, Support};
use std::path::Path;
use std::sync::Arc;

pub(crate) use policy::build;
pub(crate) use run::{RUN_ARG, run_args};
pub(crate) use token::{ENV as TOKEN_ENV, Grant, check as check_token, token_for};

/// Which sandbox a session runs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    /// None.
    Off,
    /// A plan thread: nothing writable but the temp folders and the agent's own state.
    PlanReadOnly,
    /// A side question (`chat::side`): the same read-only policy, in the bot's own folder.
    SideReadOnly,
}

impl Profile {
    /// The profile `cfg`'s agent runs under on this computer: a plan thread read only where the sandbox works (else
    /// the plan gate and the agents' own read-only holds, `codync_agent::readonly`), nothing otherwise.
    pub(crate) fn of(cfg: &BotConfig) -> Self {
        // A throwaway copy is of a folder the sandbox leaves writable (in a temporary folder): its policy hides that
        // original (`prepare`), which Landlock can't do inside a writable temporary folder without closing it.
        let copy = crate::chat::work::plan::copy::is_copy(&cfg.cwd);
        if cfg.plan && (!copy || holds_copies()) && usable_for(&cfg.backend, Path::new(&cfg.cwd)) {
            Self::PlanReadOnly
        } else {
            Self::Off
        }
    }

    /// The `kind` its analytics events carry.
    pub(crate) fn kind(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::PlanReadOnly => "plan",
            Self::SideReadOnly => "side",
        }
    }
}

/// A sandboxed start, readied ([`ready`]): the policy the agent's command runs under, and the locked paths its
/// sandbox can't block (Linux), put back after each turn and when it ends ([`restore`]).
pub(crate) struct Ready {
    pub(crate) policy: Policy,
    pub(crate) locks: Arc<Snapshot>,
}

/// Readies a sandboxed start of `cfg`'s agent under `profile` (not [`Profile::Off`]): [`prepare`], then a snapshot of
/// what it locks. A failure is reported (`sandbox_start_failed`) and the agent doesn't start.
pub(crate) fn ready(
    hub: &Hub,
    profile: Profile,
    cfg: &BotConfig,
    env: &mut Vec<(String, String)>,
    original: Option<&Path>,
) -> Result<Ready> {
    let ready = prepare(cfg, env, original).and_then(|policy| {
        let locks = codync_sandbox::snapshot_locked(&policy).map_err(anyhow::Error::from)?;
        Ok(Ready { policy, locks: Arc::new(locks) })
    });
    ready.inspect_err(|e| crate::analytics::sandbox_failed(hub, profile, e))
}

/// What a sandboxed agent ran for: where the notice that something was put back goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ran {
    /// A thread's turn: the notice is in its chat.
    Thread,
    /// A side question (`chat::side`): in its bot's chat, kept out of every session (`side: true`).
    Side,
}

/// Puts back `locks` (from [`ready`]), reports what the agent of bot `bot` had changed (count only), and tells the
/// user in `bot`'s chat which files went back. Only where the kernel can't block those writes (Linux): a change the
/// user or another agent made to one of them meanwhile is undone too, which the notice says.
pub(crate) async fn restore(hub: &Hub, bot: &str, locks: Arc<Snapshot>, ran: Ran) {
    if locks.is_empty() {
        return;
    }
    let changed = tokio::task::spawn_blocking(move || locks.restore()).await.unwrap_or_default();
    if changed.is_empty() {
        return;
    }
    tracing::warn!(bot, count = changed.len(), "a sandboxed agent changed locked files; they were put back");
    crate::analytics::sandbox_lock_restored(hub, changed.len());
    let text = put_back(&changed, dirs::home_dir().as_deref());
    let mut data = serde_json::json!({"text": text, "style": crate::agent::bot::NoticeStyle::Info});
    if ran == Ran::Side {
        data["side"] = true.into();
    }
    let lane = crate::store::Lane::main(bot);
    hub.add_entry(&lane, crate::store::EntryKind::Notice, hub.store.live_turn(bot), &data);
}

/// Files [`restore`] names at most; the rest are counted.
const NAMED: usize = 5;

/// The notice for locked files put back after a sandboxed agent changed them: which ones (under `home` as `~`), and
/// that a change made to them meanwhile from outside the sandbox was undone too.
fn put_back(changed: &[std::path::PathBuf], home: Option<&Path>) -> String {
    let name = |p: &std::path::PathBuf| match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    };
    let mut names: Vec<String> = changed.iter().take(NAMED).map(name).collect();
    if changed.len() > NAMED {
        names.push(format!("{} more", changed.len() - NAMED));
    }
    let files = if changed.len() == 1 { "a settings file" } else { "settings files" };
    format!(
        "The sandbox put back {files} the agent changed, which runs outside the sandbox later: {}. A change you or \
         another agent made to them while it ran was undone too.",
        names.join(", ")
    )
}

/// Readies a sandboxed start of `cfg`'s agent: adds to its launch environment `env` what turns its own sandbox off,
/// and returns the policy. Fails, so the agent doesn't start, where the sandbox can't run.
pub(crate) fn prepare(cfg: &BotConfig, env: &mut Vec<(String, String)>, original: Option<&Path>) -> Result<Policy> {
    if let Support::Unsupported(reason) = support() {
        bail!("This computer can't run the sandbox that holds the agent read only ({reason}), so it didn't start.");
    }
    let npm = policy::npm_cache();
    if let Err(e) = std::fs::create_dir_all(&npm) {
        tracing::warn!(error = format!("{e:#}"), "couldn't make the sandbox's npm cache");
    }
    let npm = ("npm_config_cache".to_owned(), npm.to_string_lossy().into_owned());
    for (key, value) in codync_agent::footprint::footprint(&cfg.backend, env).env.into_iter().chain([npm]) {
        env.retain(|(k, _)| *k != key);
        env.push((key, value));
    }
    let policy = build(cfg, env, original);
    // The Linux sandboxes skip a writable folder that doesn't exist, so one the agent makes on its first run (pi-acp's
    // `~/.pi/pi-acp`) is made now, where the folder above it is there.
    for dir in policy.writable.iter().filter(|d| !d.exists() && d.parent().is_some_and(Path::exists)) {
        if let Err(e) = std::fs::create_dir(dir) {
            tracing::debug!(error = format!("{e:#}"), "couldn't make an agent's folder before its sandbox");
        }
    }
    // A login profile's folders (its `CODEX_HOME`) aren't known before its launch environment: checked again here.
    if let Some(reason) = inside_writable(Path::new(&cfg.cwd), &policy.writable) {
        bail!("The sandbox can't hold the agent read only here ({reason}), so it didn't start.");
    }
    Ok(policy)
}

/// Gives `servers` (a session's MCP servers) that are Codync's own, run by `exe`, the token for `cfg` under `profile`:
/// the data folder's token is hidden in the sandbox.
pub(crate) fn give_token(secret: &str, profile: Profile, cfg: &BotConfig, exe: &Path, servers: &mut serde_json::Value) {
    if profile == Profile::Off {
        return;
    }
    let grant = Grant { bot: cfg.id.clone() };
    let token = token_for(secret, &grant);
    let exe = exe.to_string_lossy();
    for server in servers.as_array_mut().into_iter().flatten() {
        if server["command"].as_str() != Some(exe.as_ref()) {
            continue;
        }
        let entry = serde_json::json!({"name": TOKEN_ENV, "value": token});
        if let Some(env) = server["env"].as_array_mut() {
            env.retain(|e| e["name"] != TOKEN_ENV);
            env.push(entry);
        } else {
            server["env"] = serde_json::json!([entry]);
        }
    }
}

/// The policy whose reads a trusted tool checks for `cfg` before acting on a path its agent named (`send_file`,
/// `publish_artifact`): none when its agent isn't sandboxed.
pub(crate) fn reader(cfg: &BotConfig) -> Option<Policy> {
    match Profile::of(cfg) {
        Profile::Off => None,
        // A copy's original holds the same files as the copy, so the host may read it for the thread.
        Profile::PlanReadOnly | Profile::SideReadOnly => Some(build(cfg, &[], None)),
    }
}

/// Fails when `policy` (from [`reader`]) hides `path` from the agent.
pub(crate) fn check_read(policy: Option<&Policy>, path: &Path) -> Result<()> {
    if policy.is_some_and(|p| !p.reads(path)) {
        bail!("{} is outside what this bot's sandbox can read", path.display());
    }
    Ok(())
}

/// Turns the sandbox off for a whole host (`off`): the e2e test hosts, whose scripted agents log into the folder
/// they work in. Unit tests never sandbox: their agents start through the test binary, which has no `sandbox-run`.
const SWITCH: &str = "CODYNC_SANDBOX";

/// What this computer's kernel can enforce (cached), as far as the host uses it: on Windows the crate has the MXC
/// backend, but the host starts agents through `/bin/sh` and doesn't run them in it yet.
pub(crate) fn support() -> Support {
    if cfg!(test) || std::env::var_os(SWITCH).is_some_and(|v| v == "off") {
        return Support::Unsupported(format!("turned off on this host ({SWITCH}=off)"));
    }
    if cfg!(windows) {
        return Support::Unsupported("Codync doesn't run agents in the Windows sandbox yet".into());
    }
    // Landlock before ABI 3 (Linux 6.2) can't stop a read-only file being truncated: plans keep the gate there.
    #[cfg(target_os = "linux")]
    if codync_sandbox::backend() == codync_sandbox::Backend::Landlock && codync_sandbox::landlock_abi() < 3 {
        return Support::Unsupported(format!(
            "this Linux kernel can't keep files read only without bubblewrap (Linux 6.2 or later can): {}",
            codync_sandbox::probe().reason()
        ));
    }
    // Hidden paths that don't exist yet are covered by their folder, which can't be done inside a writable one.
    if dirs::home_dir().is_some_and(|home| in_temp(&home)) {
        return Support::Unsupported(
            "the home folder is inside a temporary folder, which the sandbox leaves writable".into(),
        );
    }
    codync_sandbox::probe()
}

/// Whether the sandbox can run here at all (fully or with gaps).
pub(crate) fn usable() -> bool {
    support().is_usable()
}

/// Whether the sandbox holds a plan's throwaway copy: its policy hides the original, in a temporary folder, which
/// Landlock can't do inside a writable folder without closing it.
pub(crate) fn holds_copies() -> bool {
    !cfg!(target_os = "linux") || codync_sandbox::backend() != codync_sandbox::Backend::Landlock
}

/// Why the sandbox can't hold a plan thread of agent `backend` working in `folder` read only on this computer, if it
/// can't. The agent's own gap first: it stays whatever the computer installs.
pub(crate) fn unavailable_for(backend: &str, folder: &Path) -> Option<String> {
    if let Some(gap) = codync_agent::footprint::sandbox_gap(backend) {
        return Some(gap.to_owned());
    }
    if let Support::Unsupported(reason) = support() {
        return Some(reason);
    }
    if in_temp(folder) {
        return Some(format!("{} is inside a temporary folder, which the sandbox leaves writable", folder.display()));
    }
    inside_writable(folder, &policy::writable_roots(backend, &[]))
}

/// Why `folder` can't be held read only, if a folder the sandbox leaves writable (the agent's own state, say
/// `CODEX_HOME`) holds it.
fn inside_writable(folder: &Path, writable: &[std::path::PathBuf]) -> Option<String> {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let folder = canonical(folder);
    writable.iter().find(|root| folder.starts_with(canonical(root))).map(|root| {
        format!(
            "{} is inside {}, which the agent writes, so the sandbox leaves it writable",
            folder.display(),
            root.display()
        )
    })
}

/// Whether the sandbox holds a plan thread of agent `backend` working in `folder` read only.
pub(crate) fn usable_for(backend: &str, folder: &Path) -> bool {
    unavailable_for(backend, folder).is_none()
}

/// Whether `path` lies in a temporary folder every sandboxed agent may write (`Policy::read_only`).
fn in_temp(path: &Path) -> bool {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let path = canonical(path);
    path.is_absolute()
        && codync_sandbox::temp_folders().iter().any(|temp| path.starts_with(temp) || path.starts_with(canonical(temp)))
}

/// The command line that runs `command` (one program and its arguments, as a shell line) under `policy`, through
/// `exe` (this host): the shell `exec`s it, so signals reach it.
pub(crate) fn wrap_command(exe: &Path, command: &str, policy: &Policy) -> Result<String> {
    wrap_line(exe, &format!("exec {command}"), policy)
}

/// The command line that runs shell line `line` (any: variables, `&&`) under `policy`, through `exe`.
pub(crate) fn wrap_line(exe: &Path, line: &str, policy: &Policy) -> Result<String> {
    if let Support::Unsupported(reason) = support() {
        bail!("Sandbox isn't available on this computer: {reason}");
    }
    let policy = serde_json::to_string(policy)?;
    let quote = |s: &str| shlex::try_quote(s).map(std::borrow::Cow::into_owned);
    Ok(format!("{} {RUN_ARG} {} -- /bin/sh -c {}", quote(&exe.to_string_lossy())?, quote(&policy)?, quote(line)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_project_inside_a_folder_the_agent_writes_is_never_held_by_the_sandbox() {
        let codex_home = PathBuf::from("/home/me/work");
        let writable = [codex_home.clone()];
        let reason = inside_writable(Path::new("/home/me/work/repo"), &writable).expect("refused");
        assert!(reason.contains("/home/me/work"), "{reason}");
        assert_eq!(inside_writable(Path::new("/home/me/project"), &writable), None);
        assert_eq!(
            inside_writable(Path::new("/home/me"), &writable),
            None,
            "a writable folder inside it is the agent's own"
        );
    }

    #[test]
    fn only_a_plan_thread_is_sandboxed_and_only_where_the_sandbox_works() {
        let mut cfg = crate::chat::calls::context::tests::bot("b1", "Mika", "/tmp");
        assert_eq!(Profile::of(&cfg), Profile::Off);
        cfg.plan = true;
        assert_eq!(Profile::of(&cfg), Profile::Off, "a project in a temporary folder keeps the gate");
        cfg.cwd = dirs::home_dir().unwrap().to_string_lossy().into_owned();
        assert_eq!(Profile::of(&cfg), if usable() { Profile::PlanReadOnly } else { Profile::Off });
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_inside_a_temporary_folder_is_never_held_by_the_sandbox() {
        let temp = std::env::temp_dir().join(format!("codync-in-temp-{}", std::process::id()));
        std::fs::create_dir_all(&temp).unwrap();
        assert!(in_temp(&temp));
        assert!(in_temp(Path::new("/tmp/project")));
        assert!(!usable_for("claude", &temp));
        assert!(unavailable_for("claude", &temp).is_some());
        assert!(!in_temp(&dirs::home_dir().unwrap()) || !usable());
        std::fs::remove_dir_all(&temp).unwrap();
    }

    #[test]
    fn the_put_back_notice_names_the_files_under_the_home_and_counts_the_rest() {
        let home = Path::new("/home/u");
        let one = put_back(&[home.join(".claude/settings.json")], Some(home));
        assert!(one.starts_with("The sandbox put back a settings file"), "{one}");
        assert!(one.contains("~/.claude/settings.json") && one.contains("undone too"), "{one}");
        let many: Vec<_> = (0..7).map(|i| PathBuf::from(format!("/etc/x{i}"))).collect();
        let text = put_back(&many, Some(home));
        assert!(text.contains("settings files") && text.contains("/etc/x4, 2 more"), "{text}");
        assert!(!text.contains("/etc/x5"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn the_wrapped_line_keeps_the_command_whole_after_the_helper() {
        if !usable() {
            return;
        }
        let line = wrap_command(Path::new("/opt/codync host"), "claude --x 'a b'", &Policy::read_only()).unwrap();
        let words = shlex::split(&line).unwrap();
        assert_eq!(words[0], "/opt/codync host");
        assert_eq!(words[1], "sandbox-run");
        assert!(serde_json::from_str::<Policy>(&words[2]).is_ok());
        assert_eq!(&words[3..], ["--", "/bin/sh", "-c", "exec claude --x 'a b'"]);
    }
}
