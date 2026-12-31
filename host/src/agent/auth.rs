//! Signing agents in the ACP way, so every agent that speaks ACP can be set up
//! from Codync, not just the ones we know by name.
//!
//! A check starts the agent and reads the `authMethods` it advertises. An agent that
//! reports its login (`_auth/status_update`) is believed; when its report doesn't
//! come, the harness's own CLI check decides, else it can't tell (a session proves
//! nothing for it). Other agents get `session/new`: `-32000` means it needs signing
//! in (`WorkBuddy` opens one signed out, so its account tells). Methods come in three kinds:
//! - terminal: a command (the agent's `_meta.terminal-auth`, or its own binary
//!   with `args`), run in a setup terminal (`term`);
//! - agent: the agent signs itself in on `authenticate` (usually a browser on
//!   this computer);
//! - env var: keys the user types, kept in the store and handed to the agent's
//!   environment on every launch (on a Codync Cloud computer, provider keys through its keeper: `proxied`).

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::agent::login_profiles::Login;
use crate::hub::Hub;
use crate::keeper::client::Grants;
use crate::remote::managed::is_managed;
use crate::store::{BotConfig, Store};
use anyhow::{Result, bail};
use codync_agent::acp::{self, AUTH_REQUIRED, Incoming, RpcError};
use codync_agent::backends;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

mod agent;
mod model_cache;
mod models;
mod proxied;
mod used;
pub use agent::authenticate;
use agent::{NotDownloaded, start, start_downloaded};
pub(crate) use agent::{Started, authenticate_account, on_computer, start_with};
pub use codync_agent::acp::auth::{Method, MethodKind};
use codync_agent::acp::auth::{methods, reported_login};
pub use model_cache::{
    Wanted as ModelListWanted, forget as forget_model_list, kept as kept_models, shared_models,
    signed_in as model_list_signed_in, warm as warm_models,
};
pub use models::{InFlight, custom_models, models};
pub(crate) use proxied::through_keeper;
pub(crate) use used::{note as note_used, seed as seed_used};

/// What the last check found for one backend.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub signed_in: Option<bool>,
    /// The agent's own words when it wants signing in (can hold a pairing code).
    pub detail: Option<String>,
    pub methods: Vec<Method>,
}

static CHECKED: Mutex<BTreeMap<String, Status>> = Mutex::new(BTreeMap::new());

/// Where probe sessions live, away from the user's projects.
pub(crate) fn probe_dir() -> PathBuf {
    crate::service::data_dir().join("probe")
}

/// Where `backend`'s saved keys are. A login profile's are in a slot of its own (`login_profiles::keys`).
/// Saved under the agent's id, also for its registry build's (Antigravity's usage runs `antigravity-acp`).
fn env_slot(backend: &str) -> String {
    format!("agent-env:{}", backends::agent_id(backend))
}

/// The variables saved in `slot` that agents may read: all of them, except a cloud computer's proxied ones.
fn visible(store: &Store, slot: &str) -> Result<BTreeMap<String, String>> {
    let Some(raw) = crate::market::vault::read(store, slot)? else {
        return Ok(BTreeMap::new());
    };
    Ok(serde_json::from_str(&raw)?)
}

/// What the user typed (name → value) as changes: an empty value removes the variable.
pub(crate) fn env_changes(vars: &Map<String, Value>) -> Result<Vec<(String, Option<String>)>> {
    let mut changes = Vec::new();
    for (k, v) in vars {
        if !codync_agent::shell::is_env_name(k) {
            bail!("`{k}` isn't an environment variable name");
        }
        changes.push((k.clone(), v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)));
    }
    Ok(changes)
}

/// Applies `changes` (a value, or `None` to remove it) to `saved`: the names removed.
fn apply(saved: &mut BTreeMap<String, String>, changes: &[(String, Option<String>)]) -> BTreeSet<String> {
    let mut removed = BTreeSet::new();
    for (name, value) in changes {
        if let Some(value) = value {
            saved.insert(name.clone(), value.clone());
        } else {
            saved.remove(name);
            removed.insert(name.clone());
        }
    }
    removed
}

/// Applies `changes` to the variables saved in `slot`. On a Codync Cloud computer, provider keys go to its keeper
/// (`proxied`).
pub(crate) fn save_env(store: &Store, slot: &str, changes: &[(String, Option<String>)]) -> Result<()> {
    if is_managed(store) {
        return proxied::save(store, slot, changes);
    }
    let mut saved = visible(store, slot)?;
    apply(&mut saved, changes);
    crate::market::vault::write(store, slot, &serde_json::to_string(&saved)?)
}

/// Deletes every variable saved in `slot`, proxied ones too. Needs no open vault.
pub(crate) fn forget_env(store: &Store, slot: &str) -> Result<()> {
    if is_managed(store) {
        proxied::forget(store, slot)?;
    }
    crate::market::vault::delete(store, slot)
}

/// The variables saved in `slot` but those `skip` names (each with the address saved for it), as environment for
/// a process, and the grants a cloud computer's proxied ones are on: the process holds those for as long as it runs
/// (`Acp::hold`); dropping them revokes them.
pub(crate) fn env_without(store: &Store, slot: &str, skip: &[&str]) -> Result<(Vec<(String, String)>, Grants)> {
    let mut saved = visible(store, slot)?;
    for key in skip {
        if saved.remove(*key).is_some()
            && let Some(address) = proxied::address_of(key)
        {
            saved.remove(address);
        }
    }
    let mut env: Vec<(String, String)> = saved.into_iter().collect();
    let mut grants = Grants::default();
    if is_managed(store) {
        proxied::add(store, slot, skip, &mut env, &mut grants)?;
    }
    Ok((env, grants))
}

/// The variables saved for `backend`, for a sign-in check of its default login (`None`: some are, in a vault that is
/// closed or can't be read).
pub fn saved_vars(store: &Store, backend: &str) -> Option<Vec<(String, String)>> {
    match visible(store, &env_slot(backend)) {
        Ok(vars) => Some(vars.into_iter().collect()),
        Err(e) => {
            tracing::info!(backend, error = format!("{e:#}"), "checking the sign-in without the saved variables");
            None
        }
    }
}

/// One saved value its agent reads as is (a folder, such as `CODEX_HOME`); never a proxied key.
pub fn saved_value(store: &Store, backend: &str, name: &str) -> Result<Option<String>> {
    slot_value(store, &env_slot(backend), name)
}

/// One value saved in vault slot `slot`, read as is; never a proxied key.
pub(crate) fn slot_value(store: &Store, slot: &str, name: &str) -> Result<Option<String>> {
    Ok(visible(store, slot)?.remove(name))
}

/// The value [`launch_env`] gives variable `name` (a folder, such as `CODEX_HOME`) for `backend` on
/// `login_profile`: the profile's own, else the one saved for the agent; none where neither sets it (the process
/// then has the host's). Read without starting anything, nor a proxied key.
pub fn launch_value(store: &Store, backend: &str, login_profile: Option<&str>, name: &str) -> Result<Option<String>> {
    if let Some(value) = crate::agent::login_profiles::value(store, backend, login_profile, name)? {
        return Ok(Some(value));
    }
    let on_profile = crate::agent::login_profiles::vars(store, backend, login_profile).is_some();
    if on_profile && crate::agent::login_profiles::login_keys(backend).contains(&name) {
        return Ok(None);
    }
    saved_value(store, backend, name)
}

/// The environment `backend`'s process starts with on `login_profile` (none: the computer's own login): the saved
/// keys, what the harness needs to start, and the login profile's own (and [`env_without`]'s grants).
pub fn launch_env(
    store: &Store,
    backend: &str,
    login_profile: Option<&str>,
) -> Result<(Vec<(String, String)>, Grants)> {
    let (own, own_grants) = crate::agent::login_profiles::env(store, backend, login_profile)?;
    // A login profile wins over a key saved for the agent, which the agent would run on instead.
    let login_keys = if own.is_empty() { &[] } else { crate::agent::login_profiles::login_keys(backend) };
    let (mut env, mut grants) = env_without(store, &env_slot(backend), login_keys)?;
    grants.absorb(own_grants);
    backends::apply_process_env(backend, &mut env);
    // And its variables over the ones the user saved for the agent.
    env.retain(|(name, _)| !own.iter().any(|(set, _)| set == name));
    env.extend(own);
    Ok((env, grants))
}

/// The `result` of a prompt to `bot`'s agent on `model` in `folder` (the one its session works in, which says which
/// configs it read), an error as its chat says it: a provider's refusal names the provider, and the variables its
/// settings read that [`launch_env`] doesn't set (`acp::provider_auth`).
pub(crate) async fn prompt_result<T>(
    hub: &Arc<Hub>,
    bot: &BotConfig,
    folder: &str,
    result: Result<T>,
    model: Option<&str>,
) -> Result<T> {
    let error = match result {
        Err(e) if acp::provider_auth::on_a_providers_account(&bot.backend, model) => e,
        result => return result,
    };
    let (hub, bot, model) = (hub.clone(), bot.clone(), model.map(str::to_owned));
    let folder = Path::new(folder).to_owned();
    let named = move || {
        acp::provider_auth::prompt_error(error, &bot.backend, model.as_deref(), |model| {
            match launch_env(&hub.store, &bot.backend, bot.login_profile.as_deref()) {
                Ok((env, _grants)) => acp::provider_auth::unset_variables(model, &env, &folder),
                Err(e) => {
                    tracing::info!(error = format!("{e:#}"), "can't tell which variables the refused provider lacks");
                    Vec::new()
                }
            }
        })
    };
    Err(tokio::task::spawn_blocking(named).await?)
}

/// Whether [`launch_env`] reads the vault, which has to be open then: keys are saved for the agent, or it runs on
/// an API key login profile.
pub fn launch_reads_vault(store: &Store, backend: &str, login_profile: Option<&str>) -> Result<bool> {
    Ok(crate::market::vault::saved(store, &env_slot(backend))?
        || crate::agent::login_profiles::reads_vault(store, backend, login_profile))
}

/// Opens the vault where [`launch_env`] reads it: a restarted host keeps it closed until something opens it, and an
/// agent with saved keys can't start before (#1370).
pub async fn open_vault(hub: &Arc<Hub>, backend: &str, login_profile: Option<&str>) -> Result<()> {
    if launch_reads_vault(&hub.store, backend, login_profile)? {
        crate::market::vault::unlock(hub.clone()).await?;
    }
    Ok(())
}

/// Which of `names` [`launch_env`] sets, answered from the saved names alone (no vault, no grant), read once.
pub fn launch_sets<'a>(store: &Store, backend: &str, login_profile: Option<&str>, names: &[&'a str]) -> Vec<&'a str> {
    let saved = saved_env(store, backend).unwrap_or_default();
    let in_saved = |name: &str| saved.iter().any(|k| k == name);
    let own = crate::agent::login_profiles::vars(store, backend, login_profile);
    let login_keys = crate::agent::login_profiles::login_keys(backend);
    let sets = |name: &str| match &own {
        Some(own) => own.iter().any(|k| k == name) || (!login_keys.contains(&name) && in_saved(name)),
        None => in_saved(name),
    };
    names.iter().copied().filter(|name| sets(name)).collect()
}

/// Names of the variables saved in `slot` (values never leave the host), proxied ones too.
pub(crate) fn saved_names(store: &Store, slot: &str) -> Result<Vec<String>> {
    let mut names: Vec<String> = visible(store, slot)?.into_keys().collect();
    if is_managed(store) {
        names.extend(proxied::names(store, slot)?);
        names.sort();
    }
    Ok(names)
}

/// Names of the keys saved for `backend`.
pub(crate) fn saved_env(store: &Store, backend: &str) -> Result<Vec<String>> {
    saved_names(store, &env_slot(backend))
}

/// Whether a sign-in check may download the agent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetch {
    /// The user asked for it: an agent with only its registry build downloads it, as a bot's first start would.
    Allowed,
    /// A check the user didn't ask for (a new bot's): an agent whose registry build isn't on this computer yet can't
    /// tell, instead of downloading it.
    OnComputer,
}

/// Runs a check and returns `{signedIn, detail, methods, savedEnv}`.
pub async fn check(store: &Store, backend: &str) -> Result<Value> {
    checked(store, backend, Fetch::Allowed).await
}

/// What [`check`] says of `backend`'s sign-in (`None`: can't tell), starting the agent only as `fetch` lets it.
#[cfg_attr(test, expect(dead_code, reason = "agent_sign_in's tests answer its checks themselves"))]
pub async fn check_signed_in(store: &Store, backend: &str, fetch: Fetch) -> Result<Option<bool>> {
    Ok(checked(store, backend, fetch).await?["signedIn"].as_bool())
}

/// `error` is a check's that didn't run the agent, its registry build not on this computer yet ([`Fetch::OnComputer`]).
pub fn not_downloaded(error: &anyhow::Error) -> bool {
    error.is::<NotDownloaded>()
}

async fn checked(store: &Store, backend: &str, fetch: Fetch) -> Result<Value> {
    let mut status = probe(store, backend, fetch).await?;
    status.signed_in = settled(backend, status.signed_in, &saved_vars(store, backend).unwrap_or_default()).await;
    backends::set_signed_in(backend, status.signed_in);
    CHECKED.locked().insert(backend.to_owned(), status.clone());
    let mut v = serde_json::to_value(&status)?;
    v["savedEnv"] = json!(saved_env(store, backend)?);
    // Codync's own sign-in command (phone-friendly device flows where the CLI has one).
    v["login"] = json!(backends::login_available(backend));
    Ok(v)
}

/// What a check that found `probe` shows, on the variables `env` saved for `backend`.
async fn settled(backend: &str, probe: Option<bool>, env: &[(String, String)]) -> Option<bool> {
    // Only what the agent said ends a refusal, so the remembered answer comes after it.
    let status = backends::apply_prompt_refusal(backend, probe, env).await;
    // Where a session proves nothing, a check that can't tell keeps what the last sign-in showed.
    if status.is_none() && !backends::session_proves_sign_in(backend) { backends::signed_in(backend) } else { status }
}

async fn probe(store: &Store, backend: &str, fetch: Fetch) -> Result<Status> {
    if backends::agent_checks_off() {
        return Ok(Status::default());
    }
    let started = match fetch {
        Fetch::Allowed => start(store, backend).await?,
        Fetch::OnComputer => start_downloaded(store, backend, None).await?,
    };
    let Started { acp, mut inbox, init, cmd, .. } = started;
    let methods = methods(backend, &init, &cmd.program);
    // Held until the check below is done.
    let (vars, _grants) = launch_env(store, backend, None)?;
    if let ControlFlow::Break(signed_in) = login_without_session(&init, &mut inbox, backend, &vars).await {
        acp.kill().await;
        return Ok(Status { signed_in, detail: None, methods });
    }
    let dir = probe_dir();
    tokio::fs::create_dir_all(&dir).await?;
    let res = tokio::time::timeout(Duration::from_mins(1), async {
        acp.request("session/new", json!({"cwd": dir, "mcpServers": []})).await?;
        // WorkBuddy opens a session before it has a token: its account says whether it's signed in.
        Ok::<_, anyhow::Error>(if backends::session_proves_sign_in(backend) {
            Some(true)
        } else {
            acp::codebuddy::signed_in(&acp).await
        })
    })
    .await;
    acp.kill().await;
    let (signed_in, detail) = match res {
        Ok(Ok(signed_in)) => (signed_in, None),
        Ok(Err(e)) => match e.downcast_ref::<RpcError>() {
            Some(r) if r.code == AUTH_REQUIRED => (Some(false), Some(r.message.clone())),
            _ => (None, Some(format!("{e:#}"))),
        },
        Err(_) => (None, None),
    };
    Ok(Status { signed_in, detail, methods })
}

/// `Break`: the login of an agent that reports it, never judged by a session: Claude's adapter
/// opens one without checking the login, which then fails at the first prompt. When its report
/// doesn't come (the adapter gives its own `claude auth status` 5 s, too few on many Windows
/// computers), the harness's CLI check decides, with more time and the agent's `env`, else it
/// can't tell. `Continue`: the agent doesn't report its login, so a session tells.
async fn login_without_session(
    init: &Value,
    inbox: &mut mpsc::UnboundedReceiver<Incoming>,
    backend: &str,
    env: &[(String, String)],
) -> ControlFlow<Option<bool>> {
    if !init["agentCapabilities"]["_meta"]["authStatus"].is_object() {
        return ControlFlow::Continue(());
    }
    if let Some(reported) = reported_login(inbox).await {
        return ControlFlow::Break(Some(reported));
    }
    ControlFlow::Break(match backends::harness(backend) {
        Some(h) => backends::cli_signed_in(h, env).await,
        None => None,
    })
}

/// The terminal command for a method found by the last check.
pub fn terminal_command(backend: &str, method: &str) -> Option<String> {
    CHECKED.locked().get(backend)?.methods.iter().find(|m| m.id == method).and_then(|m| match &m.kind {
        MethodKind::Terminal { command } => Some(command.clone()),
        _ => None,
    })
}

/// Saves the keys for an env-var method (empty values remove them), then re-checks.
pub async fn set_env(hub: &Hub, backend: &str, vars: &Map<String, Value>) -> Result<Value> {
    save_env(&hub.store, &env_slot(backend), &env_changes(vars)?)?;
    keys_changed(hub, backend, None);
    // New keys are a new sign-in: the prompt the old ones got refused no longer counts.
    backends::clear_prompt_refused(backend);
    check(&hub.store, backend).await
}

/// The user changed the keys `backend` starts with on `login_profile`, or on its default login: the bots it runs
/// there start it again before their next turn, so with the new ones.
pub fn keys_changed(hub: &Hub, backend: &str, login_profile: Option<&str>) {
    let login = Login { backend: backend.to_owned(), profile: login_profile.map(str::to_owned) };
    hub.send_each(|| Cmd::KeysChanged(login.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_agent_that_reports_its_login_is_never_judged_by_a_session() {
        let reports = json!({"agentCapabilities": {"_meta": {"authStatus": {}}}});
        let (tx, mut rx) = mpsc::unbounded_channel();
        tx.send(Incoming::Notification {
            method: "_auth/status_update".into(),
            params: json!({"authStatus": {"kind": "none"}}),
        })
        .unwrap();
        assert_eq!(login_without_session(&reports, &mut rx, "x", &[]).await, ControlFlow::Break(Some(false)));
        drop(tx);
        // No report and no CLI check: it can't tell, and still opens no session.
        assert_eq!(login_without_session(&reports, &mut rx, "x", &[]).await, ControlFlow::Break(None));
        assert_eq!(login_without_session(&json!({}), &mut rx, "x", &[]).await, ControlFlow::Continue(()));
    }

    #[tokio::test]
    async fn a_check_that_cant_tell_leaves_a_refused_login_signed_out() {
        // As a prompt refused for auth leaves it.
        backends::set_signed_in("workbuddy", Some(false));
        backends::note_prompt_refused("workbuddy", &[]);
        assert_eq!(settled("workbuddy", None, &[]).await, Some(false), "what the last sign-in showed");
        assert_eq!(settled("workbuddy", Some(true), &[]).await, Some(false), "still the login that was refused");
        backends::clear_prompt_refused("workbuddy");
        assert_eq!(settled("workbuddy", Some(true), &[]).await, Some(true));
        backends::set_signed_in("workbuddy", None);
    }

    /// The `WorkBuddy` app reads the same file: a sign-in that never came about must not sign it out (#369).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_sign_in_leaves_workbuddys_saved_session_in_place() {
        crate::agent::init_runtime();
        if backends::launch_candidates("workbuddy").is_ok_and(|found| !found.is_empty()) {
            return; // the real app is here: its sign-in would open a browser
        }
        let home = dirs::home_dir().unwrap();
        // This writes the file WorkBuddy's login is in, so never in the real home.
        assert_eq!(std::env::var_os("CODYNC_TEST_HOME").as_deref(), Some(home.as_os_str()), "run by temp-home.mjs");
        let base = if cfg!(target_os = "macos") { "Library/Application Support" } else { ".local/share" };
        let dir = home.join(base).join("CodeBuddyExtension/Data/Public/auth");
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("workbuddy-desktop.info");
        std::fs::write(&live, "session").unwrap();
        let hub = crate::chat::calls::context::tests::hub();
        assert!(authenticate(&hub, "workbuddy", "browser").await.is_err(), "WorkBuddy isn't installed");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["workbuddy-desktop.info"]);
        assert_eq!(std::fs::read_to_string(&live).unwrap(), "session");
    }

    #[test]
    fn a_registry_build_reads_the_settings_saved_for_its_agent() {
        assert_eq!(env_slot("antigravity-acp"), env_slot("antigravity"));
    }

    #[tokio::test]
    async fn an_antigravity_launch_clears_stale_api_key_state_inside_profile_slot() {
        let store = Store::open(Path::new(":memory:")).expect("store");
        let id = uuid::Uuid::new_v4().to_string();
        crate::agent::login_profiles::tests::insert(&store, &[(&id, "antigravity")]);
        let slot = crate::service::data_dir().join("login-profiles").join("antigravity").join(&id);
        let auth_state = slot.join("antigravity-acp/cache/acp-auth-state.json");
        std::fs::create_dir_all(auth_state.parent().expect("parent")).expect("mkdir");
        std::fs::write(&auth_state, r#"{"methodId":"gemini-api-key"}"#).expect("write stale auth state");

        let (env, _grants) = launch_env(&store, "antigravity", Some(&id)).expect("launch_env");
        assert!(
            env.iter().any(|(k, v)| k == "GEMINI_HOME" && v == &slot.to_string_lossy()),
            "profile GEMINI_HOME should be present in launch_env"
        );
        let par = codync_agent::registry::Cmd { program: "/agents/agy_acp_server.par".into(), args: String::new() };
        let launch = |cmd| backends::prepare_launch("antigravity", backends::Server::Registry, cmd, &env);
        launch(par.clone()).await.expect("prepared");
        assert!(!auth_state.exists(), "stale gemini-api-key auth state in profile slot must be cleared");

        std::fs::write(&auth_state, r#"{"methodId":"oauth-personal"}"#).expect("write oauth auth state");
        launch(par).await.expect("prepared");
        assert!(auth_state.exists(), "oauth-personal auth state in profile slot must be preserved");
        let _ = std::fs::remove_dir_all(&slot);
    }
}
