//! Agent management: which agents this computer offers for new picks, what Codync itself installed for an
//! agent (and can uninstall), and who still uses an agent. The disabled set and the managed-install records
//! are host state every client reads the same way (`annotate` on the agent list); clients only render it and
//! send intents (`setAgentEnabled`, `uninstallAgent`, `agentUsage`).

use crate::LockExt;
use crate::analytics::Refused;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use anyhow::{Result, bail};
use codync_agent::backends::{self, Install};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const DISABLED_KV: &str = "agents.disabled";
const MANAGED_KV: &str = "agents.managed";

/// Read, change and save happen under this, so two changes can't lose each other.
static CHANGING: Mutex<()> = Mutex::new(());

/// One uninstall at a time: a removal holds this from its checks to its last file, so a second uninstall
/// re-checks the agent as the first left it instead of racing it.
static UNINSTALLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What Codync installed for one agent through a setup terminal, recorded when that install finished: an npm
/// package with the prefix it landed in, or a vendor script's CLI paths. Nothing is recorded for an agent the
/// user installed themselves, or one Codync only downloaded as a registry build (its marker is the record).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Managed {
    /// `npm` or `script`.
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paths: Vec<String>,
}

/// `backend` names a harness (by its id or its registry entry's) or a registry agent: a harness answers to
/// its registry id even while the registry cache hasn't fetched that entry yet.
fn known(backend: &str) -> bool {
    backends::harness_of(backend).is_some() || codync_agent::registry::agent(backend).is_some()
}

pub(crate) fn disabled_set(store: &Store) -> BTreeSet<String> {
    store.kv_get_json::<Vec<String>>(DISABLED_KV).unwrap_or_default().into_iter().collect()
}

fn managed_map(store: &Store) -> BTreeMap<String, Managed> {
    store.kv_get_json(MANAGED_KV).unwrap_or_default()
}

/// Turns `backend` on or off for new picks. Off hides it from the agent selectors; bots already set to it
/// keep running on it (their saved pick is theirs to change).
pub fn set_enabled(store: &Store, backend: &str, enabled: bool) -> Result<()> {
    if !known(backend) {
        bail!("unknown agent {backend}");
    }
    let id = backends::agent_id(backend).to_owned();
    let _guard = CHANGING.locked();
    let mut set = disabled_set(store);
    if enabled {
        set.remove(&id);
    } else {
        set.insert(id);
    }
    store.kv_set_json(DISABLED_KV, &set.into_iter().collect::<Vec<_>>())
}

fn forget_managed(store: &Store, canonical: &str) {
    let _guard = CHANGING.locked();
    let mut map = managed_map(store);
    if map.remove(canonical).is_some()
        && let Err(error) = store.kv_set_json(MANAGED_KV, &map)
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't forget {canonical}'s managed install");
    }
}

/// Records what an install Codync ran for `backend` left on this computer, so it can uninstall exactly that
/// later. Called when an install step ends well; the PATH has been read again by then. An npm install runs
/// through Codync's own npm (`node::uninstall_global`'s twin), so its prefix is Codync's global prefix --
/// never inferred from whichever CLI `PATH` resolves now, which may be an older install elsewhere. A script's
/// CLI is recorded only when the install is what the computer runs now (`cli_before`, read before it began):
/// one the computer already ran first on `PATH` stays the user's, and Codync removes nothing it can't own.
pub fn record_install(store: &Store, backend: &str, cli_before: Option<&Path>) {
    let (Some(h), Some(cli)) = (backends::harness_of(backend), backends::cli_path(backend)) else { return };
    let managed = match h.install {
        Some(Install::Npm(pkg)) => Managed {
            kind: "npm".into(),
            package: Some(pkg.to_owned()),
            prefix: Some(crate::service::data_dir().join("node").join("global").to_string_lossy().into_owned()),
            paths: Vec::new(),
        },
        Some(Install::Script(_) | Install::Scripts { .. }) => {
            // The install's own copy only: a CLI the computer already ran is the user's, whatever the install left
            // elsewhere.
            if !cli_left_by_install(cli_before, Some(cli.as_path())) {
                return;
            }
            Managed {
                kind: "script".into(),
                package: None,
                prefix: None,
                paths: vec![cli.to_string_lossy().into_owned()],
            }
        }
        None => return,
    };
    let _guard = CHANGING.locked();
    let mut map = managed_map(store);
    map.insert(backends::agent_id(backend).to_owned(), managed);
    if let Err(error) = store.kv_set_json(MANAGED_KV, &map) {
        tracing::warn!(error = format!("{error:#}"), "couldn't record {backend}'s install");
    }
}

/// Whether an install's CLI (`now`, the one `PATH` resolves after it) is what the install put there, given the one
/// the computer ran before it: absent before, or a different path after, is the install's; the same one is the
/// computer's own and stays out of Codync's records.
fn cli_left_by_install(before: Option<&Path>, now: Option<&Path>) -> bool {
    now.is_some_and(|path| before != Some(path))
}

/// How a harness's CLI is installed, for [`kinds_for`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstallKind {
    Npm,
    Script,
}

fn install_kind(backend: &str) -> Option<InstallKind> {
    backends::harness_of(backend).and_then(|h| h.install).map(|install| match install {
        Install::Npm(_) => InstallKind::Npm,
        Install::Script(_) | Install::Scripts { .. } => InstallKind::Script,
    })
}

/// The pieces Codync has on this computer for one agent and can take away again, best name first: a
/// downloaded registry build, a global npm package it installed (recorded, or under its own folder where
/// only its installs land), a vendor script's CLI it installed the same way, an npx package in npm's cache.
/// A CLI the user installed themselves is never listed: nothing proves Codync put it here.
fn kinds_for(
    managed: Option<&Managed>,
    download: bool,
    npx: bool,
    cli: Option<&Path>,
    install: Option<InstallKind>,
    data_dir: &Path,
) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    if download {
        kinds.push("download");
    }
    let under_codync = cli.is_some_and(|path| path.starts_with(data_dir));
    let npm = match managed {
        Some(m) if m.kind == "npm" => cli.is_some(),
        _ => install == Some(InstallKind::Npm) && under_codync,
    };
    if npm {
        kinds.push("npm");
    }
    let script = match managed {
        Some(m) if m.kind == "script" => cli.is_some() || m.paths.iter().any(|path| Path::new(path).exists()),
        _ => install == Some(InstallKind::Script) && under_codync,
    };
    if script {
        kinds.push("script");
    }
    if npx {
        kinds.push("npx");
    }
    kinds
}

/// What Codync can uninstall for `backend` right now (its registry build, CLI and managed record read).
fn detected(backend: &str, managed: Option<&Managed>, data_dir: &Path) -> Vec<&'static str> {
    let build = backends::registry_build(backend);
    kinds_for(
        managed,
        build.as_ref().is_some_and(codync_agent::registry::download_installed),
        build.as_ref().is_some_and(codync_agent::registry::npx_cached),
        backends::cli_path(backend).as_deref(),
        install_kind(backend),
        data_dir,
    )
}

/// Adds each agent's `enabled` (absent on an older host means enabled, so clients read a missing field as
/// on), `uninstallable` and `uninstallKind` (the first piece [`detected`] found) to its entry of the agent
/// list. Whether Codync can uninstall something is the host's call, never guessed from `canInstall`.
pub fn annotate(store: &Store, agents: &mut [Value]) {
    let disabled = disabled_set(store);
    let managed = managed_map(store);
    let data_dir = crate::service::data_dir();
    for agent in agents {
        let Some(id) = agent["id"].as_str().map(str::to_owned) else { continue };
        let canonical = backends::agent_id(&id).to_owned();
        agent["enabled"] = json!(!disabled.contains(&canonical));
        let kinds = detected(&id, managed.get(&canonical), &data_dir);
        agent["uninstallable"] = json!(!kinds.is_empty());
        agent["uninstallKind"] = kinds.first().map_or(Value::Null, |kind| json!(kind));
    }
}

/// The names of the bots (and the owners of saved threads) still set to `backend`: their own agent, a
/// fallback step, a thread or dreaming agent, a per-agent dreaming model, or a saved task's own pick.
/// Routines and workflows hold no agent of their own: they run through their bot, so naming the bot names
/// them. Ended (archived) threads are left out: recalling one on a missing agent fails cleanly then, and a
/// forever-kept archive must not block an uninstall forever. Deleted bots are out (the trash would block).
pub fn users(store: &Store, backend: &str) -> Vec<String> {
    let canonical = backends::agent_id(backend);
    if canonical.is_empty() {
        return Vec::new();
    }
    let uses = |cfg: &BotConfig| {
        // The hidden owner box of threads without a bot keeps a default agent but picks nothing: every thread there
        // names its own, so counting the box would refuse that agent's uninstall for good, with a bot no list shows
        // and nobody can move off it.
        !cfg.is_group()
            && ((!cfg.plain && !cfg.backend.is_empty() && backends::agent_id(&cfg.backend) == canonical)
                || cfg.fallback_steps().any(|step| backends::agent_id(&step.backend) == canonical)
                || cfg.dream_models.keys().any(|agent| backends::agent_id(agent) == canonical))
    };
    let mut names: Vec<String> = Vec::new();
    let mut cfgs: Vec<BotConfig> = Vec::new();
    if let Ok(rows) = store.bots() {
        cfgs.extend(rows.into_iter().filter(|row| !row.deleted).map(|row| row.config));
    }
    if let Ok(rows) = store.thread_bots() {
        cfgs.extend(rows.into_iter().map(|row| row.config));
    }
    if let Ok(parked) = store.parked_threads() {
        cfgs.extend(parked);
    }
    for cfg in cfgs.iter().filter(|cfg| uses(cfg)) {
        if !cfg.name.is_empty() {
            names.push(cfg.name.clone());
        }
    }
    for (bot, picked) in crate::chat::work::task_setups(store) {
        if backends::agent_id(&picked) == canonical
            && let Ok(Some(row)) = store.bot(&bot)
            && !row.config.name.is_empty()
        {
            names.push(row.config.name);
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Whether a turn is running on `canonical` right now, or its setup (install or sign-in) is still going.
fn live(hub: &Hub, canonical: &str) -> bool {
    use crate::agent::term::setups::SetupState;
    if hub.terms.setups().iter().any(|setup| {
        backends::agent_id(&setup.backend) == canonical
            && matches!(setup.state, SetupState::Running | SetupState::NeedsInput)
    }) {
        return true;
    }
    hub.runtimes(|_| true).iter().any(|(id, runtime)| {
        runtime.turn_runs()
            && hub
                .store
                .bot(id)
                .ok()
                .flatten()
                .is_some_and(|row| backends::agent_id(runtime.agent(&row.config)) == canonical)
    })
}

/// Removes a file, symlink or folder tree at `path` (a script install's CLI): a symlink goes itself, never
/// what it points at.
fn remove_path(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    }
}

/// Uninstalls everything Codync installed for `backend` on this computer (see [`kinds_for`]): the npm
/// package from the prefix it landed in, a script's CLIs, the downloaded builds and the npx cache. Refused,
/// naming them, while a bot, task, fallback or dreaming pick still uses the agent, while a turn or setup
/// runs on it, and when Codync installed none of it (the user's own CLI stays theirs).
pub async fn uninstall(hub: &Arc<Hub>, backend: &str) -> Result<()> {
    if !known(backend) {
        bail!("unknown agent {backend}");
    }
    // Held through the checks and the removals: another uninstall waits, then re-checks as this one left it.
    let _removing = UNINSTALLING.lock().await;
    let canonical = backends::agent_id(backend).to_owned();
    let name = backends::harness_of(backend).map_or(backend, |h| h.name).to_owned();
    if live(hub, &canonical) {
        let why = "An agent is still running or being set up on this computer. \
                   Try again once it's done.";
        return Err(Refused::error("in_use", why));
    }
    let still = users(&hub.store, backend);
    if !still.is_empty() {
        let why = format!("{name} is still used by {}. Move them to another agent first.", still.join(", "));
        return Err(Refused::error("in_use", why));
    }
    let data_dir = crate::service::data_dir();
    let managed = managed_map(&hub.store).get(&canonical).cloned();
    let kinds = detected(backend, managed.as_ref(), &data_dir);
    let build = backends::registry_build(backend);
    let mut removed = false;
    // The fallible removals first (npm, a script's files): if one fails, the downloads are still in place.
    if kinds.contains(&"npm") {
        let (package, prefix) = npm_piece(backend, managed.as_ref(), &data_dir)
            .ok_or_else(|| anyhow::anyhow!("no npm package recorded for {name}"))?;
        codync_agent::node::uninstall_global(&package, &prefix).await?;
        removed = true;
    }
    if kinds.contains(&"script") {
        let paths = script_paths(backend, managed.as_ref());
        tokio::task::spawn_blocking(move || paths.iter().try_for_each(|path| remove_path(path))).await??;
        removed = true;
    }
    if kinds.contains(&"download")
        && let Some(build) = &build
    {
        removed |= codync_agent::registry::remove_download(build).await?;
    }
    if kinds.contains(&"npx")
        && let Some(build) = &build
    {
        removed |= codync_agent::registry::remove_npx(build).await?;
    }
    if !removed {
        let why = format!("Codync didn't install {name} on this computer, so it can't uninstall it.");
        return Err(Refused::error("not_managed", why));
    }
    forget_managed(&hub.store, &canonical);
    // A fresh install of it later starts enabled, like the first one did.
    let _ = set_enabled(&hub.store, backend, true);
    crate::chat::work::plain::forget_last(&hub.store, &canonical);
    Ok(())
}

/// The npm package and prefix an uninstall runs in: the recorded install's own, else Codync's global prefix
/// (where an unrecorded install found under Codync's folder must have landed).
fn npm_piece(backend: &str, managed: Option<&Managed>, data_dir: &Path) -> Option<(String, PathBuf)> {
    if let Some(m) = managed.filter(|m| m.kind == "npm") {
        return Some((m.package.clone()?, PathBuf::from(m.prefix.clone()?)));
    }
    let Install::Npm(pkg) = backends::harness_of(backend)?.install? else { return None };
    Some((pkg.to_owned(), data_dir.join("node").join("global")))
}

/// The CLI paths a script uninstall removes: the recorded ones, else the CLI as it resolves now.
fn script_paths(backend: &str, managed: Option<&Managed>) -> Vec<PathBuf> {
    if let Some(m) = managed.filter(|m| m.kind == "script")
        && !m.paths.is_empty()
    {
        return m.paths.iter().map(PathBuf::from).collect();
    }
    backends::cli_path(backend).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn managed(kind: &str) -> Managed {
        Managed {
            kind: kind.into(),
            package: Some("pkg".into()),
            prefix: Some("/opt/prefix".into()),
            paths: vec!["/opt/bin/agent".into()],
        }
    }

    #[test]
    fn kinds_cover_every_kind_and_only_codyncs_own_cli() {
        let data_dir = Path::new("/home/u/.codync");
        let codync_cli = Path::new("/home/u/.codync/node/global/bin/agent");
        let own_cli = Path::new("/usr/local/bin/agent");
        // A downloaded build and an npx cache are Codync's own.
        assert_eq!(kinds_for(None, true, true, None, None, data_dir), ["download", "npx"]);
        // An npm CLI under Codync's folder is its install; the computer's own copy is not.
        assert_eq!(kinds_for(None, false, false, Some(codync_cli), Some(InstallKind::Npm), data_dir), ["npm"]);
        assert_eq!(kinds_for(None, false, false, Some(own_cli), Some(InstallKind::Npm), data_dir), Vec::<&str>::new());
        // A recorded install counts wherever it landed.
        assert_eq!(
            kinds_for(Some(&managed("npm")), false, false, Some(own_cli), Some(InstallKind::Npm), data_dir),
            ["npm"]
        );
        assert_eq!(
            kinds_for(Some(&managed("script")), false, false, Some(own_cli), Some(InstallKind::Script), data_dir),
            ["script"]
        );
        // A script CLI under Codync's folder counts unrecorded; a recorded one whose CLI is gone doesn't.
        assert_eq!(kinds_for(None, false, false, Some(codync_cli), Some(InstallKind::Script), data_dir), ["script"]);
        assert_eq!(
            kinds_for(Some(&managed("script")), false, false, None, Some(InstallKind::Script), data_dir),
            Vec::<&str>::new()
        );
        // canInstall alone (own CLI, no record, nothing under Codync) proves nothing.
        assert_eq!(
            kinds_for(None, false, false, Some(own_cli), Some(InstallKind::Script), data_dir),
            Vec::<&str>::new()
        );
        assert_eq!(kinds_for(None, false, false, None, Some(InstallKind::Npm), data_dir), Vec::<&str>::new());
    }

    #[test]
    fn only_a_cli_the_install_brought_is_recorded_as_codyncs() {
        let own = Path::new("/usr/local/bin/agent");
        let installed = Path::new("/home/u/.local/bin/agent");
        // None before: the install put it there, so it is Codync's to remove.
        assert!(cli_left_by_install(None, Some(installed)));
        // The same CLI the computer already ran: a user's own copy, not the install's (it landed elsewhere, or
        // overwrote nothing this lookup sees), so uninstall must not take it.
        assert!(!cli_left_by_install(Some(own), Some(own)));
        // Another path after: the install's copy is what the computer runs now.
        assert!(cli_left_by_install(Some(own), Some(installed)));
        // Nothing resolves after it: there is no CLI to record.
        assert!(!cli_left_by_install(None, None));
        assert!(!cli_left_by_install(Some(own), None));
    }

    #[test]
    fn the_disabled_set_round_trips_by_canonical_id() {
        crate::agent::init_runtime();
        let store = Store::open(Path::new(":memory:")).expect("store");
        let off = |backend: &str| disabled_set(&store).contains(backends::agent_id(backend));
        assert!(!off("claude"));
        set_enabled(&store, "claude", false).expect("disabled");
        assert!(off("claude"));
        assert!(off("claude-acp"), "the registry id is the same agent");
        set_enabled(&store, "claude-acp", true).expect("enabled");
        assert!(!off("claude"));
        assert!(set_enabled(&store, "no-such-agent", false).is_err(), "an unknown agent can't be disabled");
    }

    fn bot(id: &str, name: &str, extra: &Value) -> BotConfig {
        let mut value = json!({"id": id, "name": name, "backend": "", "cwd": "/tmp"});
        value.as_object_mut().expect("object").extend(extra.as_object().expect("object").clone());
        serde_json::from_value(value).expect("a bot")
    }

    #[test]
    fn users_find_every_saved_pick_and_skip_deleted_bots() {
        let store = Store::open(Path::new(":memory:")).expect("store");
        let save = |cfg: &BotConfig| store.save_bot(cfg).expect("saved");
        save(&bot("b1", "Ada", &json!({"backend": "claude"})));
        save(&bot("b2", "Ben", &json!({"fallbacks": [{"backend": "claude"}]})));
        save(&bot("b3", "Cid", &json!({"dreamModels": {"claude-acp": "m1"}})));
        save(&bot("b4", "Dee", &json!({"backend": "codex"})));
        save(&bot("b5", "Eve", &json!({"backend": "claude"})));
        store.delete_bot("b5").expect("deleted");
        // A parked thread bot still holds its pick, out of the bots table.
        let thread = bot(
            &format!("{}x", crate::store::THREAD_PREFIX),
            "Tess",
            &json!({"backend": "claude-acp", "threadOf": "b1"}),
        );
        save(&thread);
        store.park_thread(&thread).expect("parked");
        assert_eq!(users(&store, "claude"), ["Ada", "Ben", "Cid", "Tess"]);
        assert_eq!(users(&store, "codex"), ["Dee"]);
        assert_eq!(users(&store, "gemini"), Vec::<String>::new());
    }

    #[test]
    fn the_hidden_owner_of_threads_without_a_bot_never_holds_an_agent() {
        let store = Store::open(Path::new(":memory:")).expect("store");
        let save = |cfg: &BotConfig| store.save_bot(cfg).expect("saved");
        // What `plain::owner()` makes: hidden, plain, named "Agents", on the default agent.
        save(&bot("owner", "Agents", &json!({"backend": "claude", "plain": true, "hidden": true})));
        assert_eq!(users(&store, "claude"), Vec::<String>::new(), "a box nobody can move holds nothing");
        // Its threads still name their own agent, so a pick there does hold it.
        let thread = bot(
            &format!("{}y", crate::store::THREAD_PREFIX),
            "Tess",
            &json!({"backend": "claude", "threadOf": "owner"}),
        );
        save(&thread);
        assert_eq!(users(&store, "claude"), ["Tess"]);
        store.delete_bot(&thread.id).expect("deleted");
        assert_eq!(users(&store, "claude"), Vec::<String>::new(), "the box still holds nothing");
    }

    #[test]
    fn remove_path_takes_files_and_links_but_not_their_targets() {
        let dir = std::env::temp_dir().join(format!("codync-agents-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let target = dir.join("target");
        std::fs::write(&target, "x").expect("target");
        let link = dir.join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).expect("link");
        #[cfg(not(unix))]
        std::fs::write(&link, "x").expect("link file");
        remove_path(&link).expect("removed");
        assert!(target.exists(), "the target stays");
        assert!(!link.exists());
        let folder = dir.join("folder");
        std::fs::create_dir_all(&folder).expect("folder");
        remove_path(&folder).expect("removed");
        assert!(!folder.exists());
        remove_path(&dir.join("gone")).expect("a missing path is fine");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
