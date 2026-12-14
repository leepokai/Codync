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
use crate::store::{BotConfig, Store};
use anyhow::{Result, bail};
use codync_sandbox::{Policy, Snapshot, Support};
use std::path::Path;
use std::sync::Arc;

pub(crate) use policy::build;
pub(crate) use run::{RUN_ARG, run_args};
pub(crate) use token::{ENV as TOKEN_ENV, Grant, Kind as GrantKind, check as check_token, token_for};

/// Which sandbox a session runs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    /// None.
    Off,
    /// A plan thread: nothing writable but the temp folders and the agent's own state.
    PlanReadOnly,
    /// A side question (`chat::side`): the same read-only policy, in the bot's own folder.
    SideReadOnly,
    /// An outside app's thread below Allow (one with a ceiling): its folder writable, but Codync's data folder (its
    /// token among it) and the user's credentials out of sight, so its agent reaches the host only through its own
    /// servers, as that thread.
    AppThread,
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

    /// The profile thread `cfg`'s agent runs under: [`Profile::of`], or for an outside app's thread below Allow
    /// [`Profile::AppThread`] where the sandbox can hold it. `Off` for such a thread means its ceiling can't be Auto
    /// (`work::access_of`).
    pub(crate) fn of_in(store: &Store, cfg: &BotConfig) -> Self {
        let held =
            crate::chat::work::external::of_thread(store, cfg).is_some_and(|by| by.level < crate::access::Level::Allow);
        Self::with_app(cfg, held)
    }

    /// [`Profile::of_in`] once whether `cfg` is an outside app's thread below Allow (`held`) is known.
    pub(crate) fn with_app(cfg: &BotConfig, held: bool) -> Self {
        match Self::of(cfg) {
            Self::Off if held && !cfg.plan && usable_for(&cfg.backend, Path::new(&cfg.cwd)) && locks_copied(cfg) => {
                Self::AppThread
            }
            profile => profile,
        }
    }

    /// The `kind` its analytics events carry.
    pub(crate) fn kind(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::PlanReadOnly => "plan",
            Self::SideReadOnly => "side",
            Self::AppThread => "app",
        }
    }
}

/// Whether the locked paths an outside app's thread `cfg` runs with can be copied before its agent starts, where the
/// kernel can't keep them read only (Landlock, Windows: `codync_sandbox::snapshot_locked`). One too large to copy (a
/// big `.idea`) leaves the thread outside the sandbox, at Ask, instead of its agent never starting.
fn locks_copied(cfg: &BotConfig) -> bool {
    // ponytail: copies them on each check (16 MiB at most, nothing on macOS or under bubblewrap); a size-only walk if
    // that ever shows.
    codync_sandbox::snapshot_locked(&build(Profile::AppThread, cfg, &[], None)).is_ok()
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
    let ready = prepare(profile, cfg, env, original).and_then(|policy| {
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
/// user in `bot`'s chat which files went back, and which couldn't. Only where the kernel can't block those writes
/// (Linux): a change the user or another agent made to one of them meanwhile is undone too, which the notice says.
pub(crate) async fn restore(hub: &Hub, bot: &str, locks: Arc<Snapshot>, ran: Ran) {
    if locks.is_empty() {
        return;
    }
    let restored = tokio::task::spawn_blocking(move || locks.restore()).await.unwrap_or_default();
    if restored.is_empty() {
        return;
    }
    tracing::warn!(
        bot,
        put_back = restored.put_back.len(),
        failed = restored.failed.len(),
        "a sandboxed agent changed locked files"
    );
    crate::analytics::sandbox_lock_restored(hub, restored.put_back.len(), restored.failed.len());
    for data in notices(&restored, dirs::home_dir().as_deref(), ran) {
        hub.add_entry(&crate::store::Lane::main(bot), crate::store::EntryKind::Notice, hub.store.live_turn(bot), &data);
    }
}

/// Files a notice of [`restore`] names at most; the rest are counted.
const NAMED: usize = 5;

/// The chat notices for what [`restore`] found: the files put back (info), and those it couldn't put back (error),
/// each named under `home` as `~`. A side question's (`ran`) stay out of every session (`side: true`).
fn notices(restored: &codync_sandbox::Restored, home: Option<&Path>, ran: Ran) -> Vec<serde_json::Value> {
    use crate::agent::bot::NoticeStyle;
    let back = (!restored.put_back.is_empty()).then(|| {
        let files = if restored.put_back.len() == 1 { "a settings file" } else { "settings files" };
        let text = format!(
            "The sandbox put back {files} the agent changed, which runs outside the sandbox later: {}. A change you \
             or another agent made to them while it ran was undone too.",
            named(&restored.put_back, home)
        );
        (text, NoticeStyle::Info)
    });
    let failed = (!restored.failed.is_empty()).then(|| {
        let text = format!(
            "The sandbox couldn't put back what the agent changed in {}, which runs outside the sandbox later. Check \
             them before the agent or another program reads them.",
            named(&restored.failed, home)
        );
        (text, NoticeStyle::Error)
    });
    back.into_iter()
        .chain(failed)
        .map(|(text, style)| {
            let mut data = serde_json::json!({"text": text, "style": style});
            if ran == Ran::Side {
                data["side"] = true.into();
            }
            data
        })
        .collect()
}

/// `paths` joined, under `home` as `~`, at most [`NAMED`] of them and then a count of the rest.
fn named(paths: &[std::path::PathBuf], home: Option<&Path>) -> String {
    let name = |p: &std::path::PathBuf| match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    };
    let mut names: Vec<String> = paths.iter().take(NAMED).map(name).collect();
    if paths.len() > NAMED {
        names.push(format!("{} more", paths.len() - NAMED));
    }
    names.join(", ")
}

/// Readies a sandboxed start of `cfg`'s agent under `profile`: adds to its launch environment `env` what turns its own
/// sandbox off, and returns the policy. Fails, so the agent doesn't start, where the sandbox can't run.
pub(crate) fn prepare(
    profile: Profile,
    cfg: &BotConfig,
    env: &mut Vec<(String, String)>,
    original: Option<&Path>,
) -> Result<Policy> {
    if let Support::Unsupported(reason) = support() {
        bail!("This computer can't run the sandbox that holds the agent ({reason}), so it didn't start.");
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
    let policy = build(profile, cfg, env, original);
    // The Linux sandboxes skip a writable folder that doesn't exist, so one the agent makes on its first run (pi-acp's
    // `~/.pi/pi-acp`) is made now, where the folder above it is there.
    for dir in policy.writable.iter().filter(|d| !d.exists() && d.parent().is_some_and(Path::exists)) {
        if let Err(e) = std::fs::create_dir(dir) {
            tracing::debug!(error = format!("{e:#}"), "couldn't make an agent's folder before its sandbox");
        }
    }
    // A login profile's folders (its `CODEX_HOME`) aren't known before its launch environment: checked again here.
    if let Some(reason) = inside_writable(Path::new(&cfg.cwd), &policy::writable_roots(&cfg.backend, env)) {
        bail!("The sandbox can't hold the agent here ({reason}), so it didn't start.");
    }
    Ok(policy)
}

/// Gives `servers` (a session's MCP servers) that are Codync's own, run by `exe`, the token for `cfg` under `profile`:
/// the data folder's token is hidden in the sandbox.
pub(crate) fn give_token(secret: &str, profile: Profile, cfg: &BotConfig, exe: &Path, servers: &mut serde_json::Value) {
    let kind = match profile {
        Profile::Off => return,
        Profile::PlanReadOnly | Profile::SideReadOnly => GrantKind::Plan,
        Profile::AppThread => GrantKind::App,
    };
    let grant = Grant { bot: cfg.id.clone(), kind };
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
pub(crate) fn reader(store: &Store, cfg: &BotConfig) -> Option<Policy> {
    match Profile::of_in(store, cfg) {
        Profile::Off => None,
        // A copy's original holds the same files as the copy, so the host may read it for the thread.
        profile => Some(build(profile, cfg, &[], None)),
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

/// What this computer's kernel can enforce (cached), as far as the host uses it.
pub(crate) fn support() -> Support {
    if cfg!(test) || std::env::var_os(SWITCH).is_some_and(|v| v == "off") {
        return Support::Unsupported(format!("turned off on this host ({SWITCH}=off)"));
    }
    // Without a signed-in desktop (a service, SSH) agents' Node or PowerShell can't start in the container: plans keep
    // the gate there rather than fail every turn.
    #[cfg(windows)]
    if codync_sandbox::without_desktop() {
        return Support::Unsupported(
            "the host runs without a signed-in desktop (as a service or over SSH), where agents can't start in the \
             Windows sandbox; start Codync from your Windows sign-in"
                .into(),
        );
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
/// Landlock can't do inside a writable folder without closing it, and MXC refuses (renaming a folder above a hidden
/// one would reveal it).
pub(crate) fn holds_copies() -> bool {
    !cfg!(windows) && (!cfg!(target_os = "linux") || codync_sandbox::backend() != codync_sandbox::Backend::Landlock)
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
    if cfg!(windows)
        && let Some(gap) = in_hidden_data(folder, &crate::service::data_dir())
    {
        return Some(gap);
    }
    inside_writable(folder, &policy::writable_roots(backend, &[]))
}

/// Windows: why a plan can't be held in `folder`, inside Codync's data folder `data` (a bot's own folder). Windows
/// PowerShell can't make a folder its location when a folder above it is denied, even one revealed for reading
/// (measured in MXC): it starts in `C:\`, so every relative path misses.
fn in_hidden_data(folder: &Path, data: &Path) -> Option<String> {
    is_inside(folder, data).then(|| {
        format!(
            "{} is inside Codync's data folder, which the Windows sandbox hides, so PowerShell couldn't work in it",
            folder.display()
        )
    })
}

/// Whether `path` is `folder` or inside it, symlinks resolved where they exist.
fn is_inside(path: &Path, folder: &Path) -> bool {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    canonical(path).starts_with(canonical(folder))
}

/// Why `folder` can't be held read only, if a folder the sandbox leaves writable (the agent's own state, say
/// `CODEX_HOME`) holds it.
fn inside_writable(folder: &Path, writable: &[std::path::PathBuf]) -> Option<String> {
    writable.iter().find(|root| is_inside(folder, root)).map(|root| {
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
/// `exe` (this host). On Unix the shell `exec`s it, so signals reach it. On Windows the policy and the command go in
/// the launch environment `env` (`run::FROM_ENV`): `cmd` can't quote JSON.
pub(crate) fn wrap_command(
    exe: &Path,
    command: &str,
    policy: &Policy,
    env: &mut Vec<(String, String)>,
) -> Result<String> {
    if let Support::Unsupported(reason) = support() {
        bail!("Sandbox isn't available on this computer: {reason}");
    }
    wrapped(exe, command, &serde_json::to_string(policy)?, env)
}

/// [`wrap_command`] once the sandbox is known to run here, with the policy as JSON.
#[cfg_attr(windows, expect(clippy::unnecessary_wraps, reason = "only Unix's quoting can fail"))]
fn wrapped(exe: &Path, command: &str, policy: &str, env: &mut Vec<(String, String)>) -> Result<String> {
    #[cfg(windows)]
    {
        for (key, value) in [(run::POLICY_ENV, policy), (run::COMMAND_ENV, command)] {
            env.retain(|(k, _)| k != key);
            env.push((key.to_owned(), value.to_owned()));
        }
        Ok(format!("{} {RUN_ARG} {}", codync_agent::shell::quote(&exe.to_string_lossy()), run::FROM_ENV))
    }
    #[cfg(unix)]
    {
        let _ = env; // Unix passes both on the command line.
        let quote = |s: &str| shlex::try_quote(s).map(std::borrow::Cow::into_owned);
        let line = format!("exec {command}");
        Ok(format!("{} {RUN_ARG} {} -- /bin/sh -c {}", quote(&exe.to_string_lossy())?, quote(policy)?, quote(&line)?))
    }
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
    fn a_folder_inside_the_data_folder_is_named_so_windows_keeps_its_hold() {
        let data = std::env::temp_dir().join(format!("codync-data-{}", std::process::id()));
        let own = data.join("bots/b1/workspace");
        std::fs::create_dir_all(&own).unwrap();
        assert!(in_hidden_data(&own, &data).is_some_and(|gap| gap.contains("PowerShell")));
        assert_eq!(in_hidden_data(&std::env::temp_dir(), &data), None, "a project outside it");
        std::fs::remove_dir_all(&data).unwrap();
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
        let one = codync_sandbox::Restored { put_back: vec![home.join(".claude/settings.json")], failed: vec![] };
        let [notice] = &notices(&one, Some(home), Ran::Thread)[..] else { panic!("one notice") };
        let text = notice["text"].as_str().unwrap();
        assert!(text.starts_with("The sandbox put back a settings file"), "{text}");
        assert!(text.contains("~/.claude/settings.json") && text.contains("undone too"), "{text}");
        assert_eq!(notice["style"], "info");
        assert!(notice.get("side").is_none(), "a thread's notice is in its session");
        let many: Vec<_> = (0..7).map(|i| PathBuf::from(format!("/etc/x{i}"))).collect();
        let text = named(&many, Some(home));
        assert!(text.ends_with("/etc/x4, 2 more") && !text.contains("/etc/x5"), "{text}");
    }

    #[test]
    fn a_file_the_sandbox_couldnt_put_back_is_an_error_not_named_as_put_back() {
        let home = Path::new("/home/u");
        let restored = codync_sandbox::Restored {
            put_back: vec![home.join(".claude/settings.json")],
            failed: vec![home.join(".codex/config.toml")],
        };
        let [back, failed] = &notices(&restored, Some(home), Ran::Side)[..] else { panic!("two notices") };
        assert!(!back["text"].as_str().unwrap().contains("config.toml"), "{back}");
        let text = failed["text"].as_str().unwrap();
        assert!(text.starts_with("The sandbox couldn't put back") && text.contains("~/.codex/config.toml"), "{text}");
        assert_eq!(failed["style"], "error");
        assert!(back["side"] == true && failed["side"] == true, "a side question's notices stay out of sessions");
    }

    #[cfg(unix)]
    #[test]
    fn the_wrapped_line_keeps_the_command_whole_after_the_helper() {
        let policy = serde_json::to_string(&Policy::read_only()).unwrap();
        let mut env = Vec::new();
        let line = wrapped(Path::new("/opt/codync host"), "claude --x 'a b'", &policy, &mut env).unwrap();
        assert!(env.is_empty(), "Unix passes everything on the command line");
        let words = shlex::split(&line).unwrap();
        assert_eq!(words[0], "/opt/codync host");
        assert_eq!(words[1], "sandbox-run");
        assert!(serde_json::from_str::<Policy>(&words[2]).is_ok());
        assert_eq!(&words[3..], ["--", "/bin/sh", "-c", "exec claude --x 'a b'"]);
    }

    /// The helper starts through `cmd`: a policy longer than a `cmd` line (8191) still reaches it in the environment.
    #[cfg(windows)]
    #[test]
    fn cmd_passes_on_a_variable_longer_than_its_line_limit() {
        let shell = codync_agent::shell::line(
            r#"powershell -NoProfile -Command "[Environment]::GetEnvironmentVariable('CODYNC_LONG').Length""#,
        );
        let output = shell.std().env("CODYNC_LONG", "x".repeat(20_000)).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "20000");
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_policy_and_the_command_go_in_the_environment() {
        let policy = serde_json::to_string(&Policy::read_only()).unwrap();
        let mut env = vec![(run::POLICY_ENV.to_owned(), "stale".to_owned())];
        let command = r#"K="a b" "C:\Program Files\node.exe" agent.js"#;
        let line = wrapped(Path::new(r"C:\Program Files\Codync\codync-host.exe"), command, &policy, &mut env).unwrap();
        assert_eq!(line, r#""C:\Program Files\Codync\codync-host.exe" sandbox-run --env"#, "no JSON for cmd to mangle");
        let get = |k: &str| env.iter().filter(|(key, _)| key == k).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        assert_eq!(get(run::POLICY_ENV), [policy.as_str()], "set once, the stale one replaced");
        assert_eq!(get(run::COMMAND_ENV), [command]);
    }
}
