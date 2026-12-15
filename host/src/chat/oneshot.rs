//! Jobs on the bot's own harness, one prompt to a throwaway agent: Codync's background jobs (dreaming, automatic
//! naming, call titles), and side questions (`chat::side`), which run in the bot's own permission mode inside the OS
//! sandbox and ask the user about what that mode asks about ([`crate::chat::side::cards`]).

use crate::agent::bot::{Adapter, Instructions};
use crate::chat::side::cards::{Outcome, Waiting};
use crate::hub::Hub;
use crate::sandbox::Profile;
use crate::store::BotConfig;
use anyhow::{Context as _, Result, anyhow, bail};
use codync_agent::acp::{self, Acp, Incoming};
use codync_agent::events::{Event, Update};
use codync_agent::modes::{Modes, Switch};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// How long the agent may work on a job, not counting the time a side question's card waits on the user.
const TIMEOUT: Duration = Duration::from_mins(3);
const DELETE_TIMEOUT: Duration = Duration::from_secs(10);

/// The job's answer is not the paused bot's: the generation moved since the job started (before the agent started,
/// while it and its session were being set up, or before the answer's cleanup finished). Callers read it as "waits
/// for the resume".
#[derive(Debug)]
pub struct Paused;

impl std::fmt::Display for Paused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the bot is paused")
    }
}

impl std::error::Error for Paused {}

/// What a job is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    /// Codync's own, on the model given, in an empty folder of Codync's: everything the agent asks is refused.
    Background(JobModel),
    /// A side question under this sandbox profile ([`Profile::Off`] only for the unit tests' fixture agent): in the
    /// bot's folder and its permission mode, on the cheapest model; what it asks becomes a card.
    Side(Profile),
}

/// Runs one prompt on a throwaway agent of the bot's harness and returns its reply.
/// Claude gets a real system prompt, no tools, no settings and no saved session; an agent with ACP
/// `systemPrompt` gets the instructions there, other harnesses inline. None of them may remember the job: an agent
/// that saves sessions and offers `session/delete` gets the job's deleted (Codex archives it), or it would show in
/// the user's own history (#346).
pub async fn one_shot(hub: &Arc<Hub>, cfg: &BotConfig, system: &str, user: &str) -> Result<String> {
    job(hub, cfg, system, user, Job::Background(JobModel::Cheapest)).await
}

/// A side question (`chat::side`) on the bot's agent: in its folder, in the bot's own permission mode, inside the OS
/// sandbox under `profile`, with no MCP servers and nothing kept. What its mode asks about is a card the user answers.
pub async fn side(hub: &Arc<Hub>, cfg: &BotConfig, system: &str, user: &str, profile: Profile) -> Result<String> {
    job(hub, cfg, system, user, Job::Side(profile)).await
}

/// Which model a background job runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobModel {
    /// The agent's cheapest (`codync_agent::models_chain::cheapest_model`): Claude's `haiku`, or behind a gateway,
    /// which may serve none (#772), the bot's. The other agents have none and run the bot's.
    Cheapest,
    /// The model and options the config names, as the bot's own runs (dreaming's picked one).
    AsSet,
}

/// [`one_shot`] on the model `model` says (dreaming's, `agent::fallback::dreaming`).
pub async fn one_shot_on(hub: &Arc<Hub>, cfg: &BotConfig, system: &str, user: &str, model: JobModel) -> Result<String> {
    job(hub, cfg, system, user, Job::Background(model)).await
}

async fn job(hub: &Arc<Hub>, cfg: &BotConfig, system: &str, user: &str, job: Job) -> Result<String> {
    // The generation this job runs under, read before anything else: the open check below and the prompt write further
    // on are both admitted against it, so a pause that runs its whole course (pause and resume) while the agent and its
    // session are being set up still refuses this job — a resume does not move the generation back.
    let epoch = hub.pause.epoch(cfg.owner());
    // Paused, or a pause transaction that has already closed admission: the job would spend, so it starts nothing at
    // all (not even the agent). The flag alone is not enough here: `Pause::block` closes admission first and saves
    // the flag after it has waited for a prompt write already in progress. It sits in `job` so every entry point
    // (`one_shot`, `side`, `one_shot_on`) is gated.
    if hub.paused(&cfg.id) || hub.pause.blocked(cfg.owner()) {
        return Err(Paused.into());
    }
    let (model, profile) = match job {
        Job::Background(model) => (model, None),
        Job::Side(profile) => (JobModel::Cheapest, Some(profile)),
    };
    // A side question's is the bot's own folder, which the sandbox keeps read only.
    let cwd = if profile.is_some() {
        cfg.cwd.clone()
    } else {
        let cwd = crate::service::data_dir().join("background");
        tokio::fs::create_dir_all(&cwd).await?;
        cwd.to_string_lossy().into_owned()
    };
    let login = cfg.login_profile.as_deref();
    if crate::agent::auth::launch_reads_vault(&hub.store, &cfg.backend, login)? {
        crate::market::vault::unlock(hub.clone()).await?;
    }
    let (mut env, grants) = crate::agent::auth::launch_env(&hub.store, &cfg.backend, login)?;
    let ready = match profile.filter(|p| *p != Profile::Off) {
        Some(profile) => Some(crate::sandbox::ready(hub, profile, cfg, &mut env, None)?),
        None => None,
    };
    let policy = ready.as_ref().map(|r| &r.policy);
    let candidates = crate::agent::bot::launch_commands(cfg).await?;
    let workspace = cwd.as_str();
    let started = crate::agent::bot::start_first(hub, cfg, candidates, &env, |candidate, mut env, _| async move {
        let (cmd, server) = crate::agent::bot::resolve_candidate(cfg, candidate, &env, |_| {}).await?;
        let mut command = [cmd.acp()];
        if profile.is_some() {
            // The bot's folder is the user's: its settings there stay as they are.
            codync_agent::own_memory::turn_off(&cfg.backend, &mut env, &mut command);
        } else {
            crate::agent::own_memory::turn_off(&cfg.backend, workspace, &mut env, &mut command).await;
        }
        if let Some(policy) = policy {
            command[0] = crate::sandbox::wrap_command(&std::env::current_exe()?, &command[0], policy, &mut env)?;
        }
        crate::agent::bot::start_agent(
            &cfg.backend,
            server,
            &command[0],
            workspace,
            &env,
            Duration::from_mins(1),
            crate::agent::bot::Background::Unreported,
        )
        .await
    })
    .await;
    let mut conn = match started {
        Ok(conn) => conn,
        Err(error) => {
            if let Some(ready) = ready {
                crate::sandbox::restore(hub, &cfg.id, ready.locks, crate::sandbox::Ran::Side).await;
            }
            return Err(error);
        }
    };
    if let (Some(_), Some(profile)) = (&ready, profile) {
        crate::analytics::sandbox_started(hub, profile, &cfg.backend);
    }
    grants.held_by(&conn.acp);
    let acp = conn.acp.clone();
    let mut opened = None;
    let result = async {
        let mut params = json!({"cwd": cwd, "mcpServers": []});
        let (text, gateway) = match conn.instructions() {
            Instructions::ClaudeMeta => {
                let (meta, gateway) = claude_job(hub, cfg, system, &env, model, profile.is_some()).await?;
                params["_meta"] = meta;
                (user.to_owned(), gateway)
            }
            Instructions::SystemPrompt => {
                params["systemPrompt"] = crate::agent::bot::system_prompt(system);
                (user.to_owned(), false)
            }
            Instructions::FirstMessage => (format!("{system}\n\n---\n\n{user}"), false),
        };
        let res = acp.request("session/new", params).await?;
        let sid = res["sessionId"].as_str().ok_or_else(|| anyhow!("agent returned no sessionId"))?.to_owned();
        opened = Some(sid.clone());
        // Same model as the bot: the harness default may be another (local) model that
        // would load next to the bot's, or a cloud one the user kept these chats away from;
        // also Claude's behind a gateway, which may serve no cheapest model (#772), and one the config names.
        let session = if conn.adapter() != Adapter::Claude || gateway || matches!(model, JobModel::AsSet) {
            crate::agent::bot::select_model(&acp, &res, &sid, cfg).await?
        } else {
            res
        };
        // A side question works in the bot's own mode, as its chat does.
        if profile.is_some() {
            bots_mode(&acp, cfg, &sid, &session).await?;
        }
        // Unlocking the vault, starting the agent and opening its session take time, and a pause can land while they
        // do: this prompt would spend for a paused bot, so it is admitted against the generation the job started
        // under. The ticket is taken in the same transaction as the pause's `block`, so a pause that lands after this
        // point waits for the write rather than racing it, and a pause that began earlier (or a resume that followed
        // one) refuses it with no await in between. The write is bounded like a turn's (`PROMPT_WRITE_TIMEOUT`), so a
        // pipe the agent stopped reading cannot hold a pause past its own deadline and then land after it: the agent
        // is killed instead, which is the one thing that makes the write impossible rather than merely late. The job
        // never hears the pause after the write: it runs on a connection of its own, outside the bot's actor, so a
        // pause saved then leaves it streaming to its own timeout (`TIMEOUT`, three minutes). Cancelling that running
        // job on a pause notice is the follow-up that bounds this one.
        let prompt = async {
            let admission = hub.pause.admit_prompt(cfg.owner(), epoch).ok_or_else(|| anyhow::Error::new(Paused))?;
            let written = tokio::time::timeout(
                crate::hub::PROMPT_WRITE_TIMEOUT,
                acp.session(&sid).prompt(json!([{"type": "text", "text": text}])),
            )
            .await;
            let Ok(answer) = written else {
                drop(admission);
                acp.kill().await;
                bail!(
                    "the background job's agent didn't accept the prompt within {}s",
                    crate::hub::PROMPT_WRITE_TIMEOUT.as_secs()
                );
            };
            let answer = answer?;
            drop(admission);
            answer.response().await
        };
        tokio::pin!(prompt);
        let deadline = tokio::time::sleep(TIMEOUT);
        tokio::pin!(deadline);
        // A side question's cards; a background job asks nobody (its requests are refused).
        let mut cards = profile.map(|_| Waiting::new(hub));
        let mut out = String::new();
        let answer = loop {
            let card_waits = cards.as_ref().is_some_and(Waiting::any);
            tokio::select! {
                r = &mut prompt => break r,
                outcome = next_card(cards.as_mut(), &cfg.backend) => match outcome {
                    // The agent goes on: it has its whole time again.
                    Outcome::Answered => deadline.as_mut().reset(tokio::time::Instant::now() + TIMEOUT),
                    Outcome::Expired { title } => bail!(crate::chat::side::cards::Expired { title }),
                },
                inc = conn.rx.recv() => {
                    let asked = match (&inc, &cards) {
                        (Some(Incoming::Request(request)), Some(_)) => request.permission(),
                        _ => None,
                    };
                    match (inc, asked, cards.as_mut()) {
                        (Some(Incoming::Request(request)), Some(permission), Some(cards)) => {
                            cards.ask(cfg, request, &permission)?;
                        }
                        (inc, _, _) => {
                            if !collect(inc, &mut out) {
                                bail!("the background job's agent exited");
                            }
                        }
                    }
                }
                // The agent's time stops while the user decides on a card.
                () = &mut deadline, if !card_waits => bail!("the background job timed out"),
            }
        };
        // Text sent just before the answer is still queued; the refusal check reads it too.
        while let Ok(inc) = conn.rx.try_recv() {
            collect(Some(inc), &mut out);
        }
        reply(answer, out)
    }
    .await;
    if let Some(sid) = opened.filter(|_| conn.deletes_sessions() && conn.adapter() != Adapter::Claude) {
        forget(&acp, &cfg.id, &sid).await;
    }
    acp.kill().await;
    if let Some(ready) = ready {
        crate::sandbox::restore(hub, &cfg.id, ready.locks, crate::sandbox::Ran::Side).await;
    }
    // A pause that began after this job was admitted leaves the job running (see the comment on its prompt write), but
    // its answer is not the paused bot's: the generation moved, so nothing uses it. Callers already read `Paused` as
    // "waits for the resume", and this makes that hold even when the resume finished before the answer did - a resume
    // does not move the generation back. The generation is read after cleanup, not before it: deleting the session and
    // restoring the sandbox are the last awaits between this answer and its caller and can take time, so a pause and
    // resume that both finish in that window must still refuse the answer.
    let generation = hub.pause.generation(cfg.owner());
    if generation.blocked || generation.epoch != epoch {
        return Err(anyhow::Error::new(Paused));
    }
    result
}

/// The next card of a side question's `cards` the user answers or lets expire; never for a job without cards.
async fn next_card(cards: Option<&mut Waiting>, agent: &str) -> Outcome {
    match cards {
        Some(cards) => cards.next(agent).await,
        None => std::future::pending().await,
    }
}

/// Puts side question session `sid` (listed as `session`) in the mode `cfg`'s bot works in, as its chat does
/// (`agent::bot::modes`): the agent's own mode of that name, else its stand-in, never a freer one. Turbo (a launch
/// flag) and Codync's own Approve automatically aren't modes the agent has: it stays in the mode it opened in, and
/// asks the user about what that mode asks about.
async fn bots_mode(acp: &Acp, cfg: &BotConfig, sid: &str, session: &Value) -> Result<()> {
    let wanted = cfg
        .mode
        .as_deref()
        .filter(|m| *m != codync_agent::modes::APPROVE && !codync_agent::turbo::is_mode(&cfg.backend, Some(m)));
    let modes = Modes::from_session(session, &cfg.backend);
    let mode = match codync_agent::modes::switch(modes.as_ref(), wanted) {
        Switch::Stay => return Ok(()),
        Switch::To(mode) | Switch::StandIn(mode) => mode,
        Switch::Missing => bail!(
            "{} doesn't have {}, the mode this bot works in, so it didn't answer.",
            crate::agent::fallback::name(&cfg.backend),
            wanted.unwrap_or_default()
        ),
    };
    let listed = modes.as_ref();
    if listed.and_then(|m| m.current.as_deref()) == Some(mode.id.as_str()) {
        return Ok(());
    }
    let (method, params) = crate::agent::bot::mode_request(sid, listed.and_then(|m| m.config_id.as_deref()), &mode.id);
    acp.request(method, params).await.with_context(|| format!("couldn't switch the agent to {}", mode.name))?;
    Ok(())
}

/// Set in Claude Code's environment, it sends the requests to a gateway instead of Anthropic.
const BASE_URL: &str = "ANTHROPIC_BASE_URL";

/// Claude's job: its `_meta`, with the env of the login's `settings.json` (#772), and whether its requests go to a
/// gateway, where the job runs on the bot's model rather than the cheapest. `side`: a side question's, which keeps
/// Claude Code's tools ([`acp::claude::side_meta`]).
async fn claude_job(
    hub: &Arc<Hub>,
    cfg: &BotConfig,
    system: &str,
    launch_env: &[(String, String)],
    job: JobModel,
    side: bool,
) -> Result<(Value, bool)> {
    let (hub, bot) = (hub.clone(), cfg.clone());
    let settings = tokio::task::spawn_blocking(move || {
        let home = crate::agent::project_settings::claude_home(&hub.store, &bot);
        home.map(|home| home.job_settings()).unwrap_or_default()
    })
    .await?;
    let gateway = behind_gateway(&settings.env, launch_env);
    let model = job_model(job, gateway, settings.model, cfg.model.as_deref());
    let meta = if side {
        acp::claude::side_meta(system, settings.env, model)
    } else {
        acp::claude::job_meta(system, settings.env, model)
    };
    Ok((meta, gateway))
}

/// Whether Claude's requests go to a gateway, which may serve no cheapest model (#772): the login's settings or the launch
/// environment set [`BASE_URL`]. Codync's own keeper doesn't count: its upstream is Anthropic.
fn behind_gateway(settings_env: &serde_json::Map<String, Value>, launch_env: &[(String, String)]) -> bool {
    settings_env.contains_key(BASE_URL)
        || (launch_env.iter().any(|(name, _)| name == BASE_URL)
            && !crate::agent::auth::through_keeper(launch_env, BASE_URL))
}

/// The model Claude's job opens on: for [`JobModel::Cheapest`] its cheapest (`haiku`), or behind a gateway the bot's;
/// for [`JobModel::AsSet`] the config's. A model the config names is `None` here (`select_model` sets it on the session);
/// none named (also an empty `bot_model`, as for `select_model`) is, behind a gateway, the one the login's settings name.
fn job_model(job: JobModel, gateway: bool, settings_model: Option<String>, bot_model: Option<&str>) -> Option<String> {
    if job == JobModel::Cheapest && !gateway {
        return codync_agent::models_chain::cheapest_model("claude").map(str::to_owned);
    }
    settings_model.filter(|_| gateway && bot_model.is_none_or(str::is_empty))
}

/// Deletes the job's session from the agent's saved history; the job's result stands either way.
async fn forget(acp: &Acp, bot: &str, sid: &str) {
    match tokio::time::timeout(DELETE_TIMEOUT, acp.request("session/delete", json!({"sessionId": sid}))).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::warn!(
                bot,
                session = sid,
                error = format!("{error:#}"),
                "couldn't delete a background job's session"
            );
        }
        Err(_) => tracing::warn!(bot, session = sid, "deleting a background job's session timed out"),
    }
}

/// The job's reply `out`, or the error its prompt `answer` ended in: also a refusal that carried `CodeBuddy`'s error
/// or streamed a limit notice (`acp::refusal`).
fn reply(answer: Result<Value>, out: String) -> Result<String> {
    answer.and_then(acp::codebuddy::prompt_result).and_then(|result| acp::refusal::prompt_result(result, &out))?;
    Ok(out)
}

/// Keeps reply text; refuses anything else the agent asks of us (a request dropped unanswered refuses itself): a
/// side question's permission requests are cards instead (`job`). False once the agent is gone.
fn collect(inc: Option<Incoming>, out: &mut String) -> bool {
    match inc {
        None | Some(Incoming::Closed { .. }) => false,
        Some(Incoming::Update(Update { event: Event::Text { text, .. }, .. })) => {
            out.push_str(&text);
            true
        }
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::{BotConfig, Store};
    use codync_agent::acp::RpcError;
    use serde_json::json;

    /// A paused bot's background job spends nothing: the check is before the agent starts, so the backend named here
    /// (which cannot launch) is never reached. If it were, the call would fail with that launch error instead.
    #[tokio::test]
    async fn a_paused_bot_starts_no_background_job() {
        let dir = std::env::temp_dir().join(format!("codync-oneshot-paused-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "oneshot-paused".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b",
            "name": "b",
            "backend": "not-an-agent",
            "cwd": dir,
            "paused": true,
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();

        let error = one_shot(&hub, &cfg, "system", "user").await.unwrap_err();
        assert!(error.downcast_ref::<Paused>().is_some(), "the job reports a pause, not a launch failure: {error:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pause transaction that has closed admission but not yet saved the flag: the job stays unstarted too, which is
    /// the window `Pause::block` opens while it waits for a turn's prompt write.
    #[tokio::test]
    async fn a_pause_in_flight_starts_no_background_job() {
        let dir = std::env::temp_dir().join(format!("codync-oneshot-blocked-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "oneshot-blocked".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b",
            "name": "b",
            "backend": "not-an-agent",
            "cwd": dir,
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        hub.pause.block("b");
        assert!(!hub.paused("b"), "the flag is not saved yet");
        let error = one_shot(&hub, &cfg, "system", "user").await.unwrap_err();
        assert!(error.downcast_ref::<Paused>().is_some(), "a closed admission is a pause: {error:#}");
        hub.pause.unblock("b");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Waits until the fixture's barrier file `path` exists.
    async fn wait_for_file(path: &std::path::Path) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !path.exists() {
            assert!(std::time::Instant::now() < deadline, "timed out waiting for {}", path.display());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A pause that runs its whole course (pause, then resume) while the job's session is being deleted must still
    /// refuse the job: its answer was the pre-pause bot's, and callers like naming and call titles already read
    /// `Paused` as "waits for the resume". The fixture holds `session/delete` until released, so the ordering is
    /// exact: the answer is in, the cleanup has begun, and only then do the pause and resume land.
    #[tokio::test]
    async fn a_pause_and_resume_during_cleanup_still_refuses_the_answer() {
        let python = if cfg!(windows) { "python" } else { "python3" };
        if std::process::Command::new(python).arg("--version").output().is_err() {
            eprintln!("skipping: Python not available");
            return;
        }
        let dir = std::env::temp_dir().join(format!("codync-oneshot-cleanup-{}", uuid::Uuid::new_v4()));
        let barrier = dir.join("barrier");
        std::fs::create_dir_all(&barrier).unwrap();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/paused_cleanup_agent.py");
        let command = format!("{python} -X utf8 -u \"{}\" \"{}\"", fixture.display(), barrier.display());
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Arc::new(Hub::new(
            store,
            "oneshot-cleanup".into(),
            Identity::load_or_create(&dir).unwrap(),
            "test".into(),
            0,
        ));
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b",
            "name": "b",
            "backend": "custom",
            "command": command,
            "cwd": dir,
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();

        let job = tokio::spawn({
            let (hub, cfg) = (hub.clone(), cfg.clone());
            async move { one_shot(&hub, &cfg, "system", "user").await }
        });
        // The answer is in and the job is deleting its session: the cleanup is now the only thing between it and
        // its caller.
        wait_for_file(&barrier.join("delete.entered")).await;
        hub.pause.block(cfg.owner());
        hub.pause.unblock(cfg.owner());
        std::fs::write(barrier.join("delete.release"), "").unwrap();

        let result = job.await.unwrap();
        assert!(
            result.as_ref().err().is_some_and(|error| error.downcast_ref::<Paused>().is_some()),
            "a pre-pause answer survived a pause and resume during cleanup: {result:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn claudes_job_gets_the_settings_env_and_no_haiku_behind_a_gateway() {
        let dir = std::env::temp_dir().join(format!("codync-oneshot-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("profile");
        let settings =
            json!({"model": "gw-model", "env": {"ANTHROPIC_BASE_URL": "http://gw", "ANTHROPIC_AUTH_TOKEN": "t"}});
        std::fs::write(dir.join("settings.json"), settings.to_string()).expect("settings");
        let job = codync_agent::project_mcp::ClaudeHome::ConfigDir(dir.clone()).job_settings();
        std::fs::remove_dir_all(dir).expect("cleanup");
        let gateway = behind_gateway(&job.env, &[]);
        assert!(gateway);
        assert_eq!(
            job_model(JobModel::Cheapest, gateway, job.model.clone(), None).as_deref(),
            Some("gw-model"),
            "the settings' model"
        );
        assert_eq!(
            job_model(JobModel::Cheapest, gateway, job.model, Some("opus")),
            None,
            "the bot's, through select_model"
        );
        assert_eq!(
            job_model(JobModel::Cheapest, gateway, Some("gw-model".into()), Some("")).as_deref(),
            Some("gw-model"),
            "none named"
        );
        assert!(!behind_gateway(&serde_json::Map::new(), &[]));
        assert_eq!(
            job_model(JobModel::Cheapest, false, Some("gw-model".into()), Some("opus")).as_deref(),
            Some("haiku")
        );
        // As set: the config's model through select_model, or with none named the settings' behind a gateway (#772).
        assert_eq!(job_model(JobModel::AsSet, false, Some("gw-model".into()), None), None);
        assert_eq!(job_model(JobModel::AsSet, true, Some("gw-model".into()), Some("opus")), None);
        assert_eq!(job_model(JobModel::AsSet, true, Some("gw-model".into()), None).as_deref(), Some("gw-model"));
    }

    #[test]
    fn a_gateway_in_the_launch_env_counts_but_codyncs_own_keeper_doesnt() {
        let none = serde_json::Map::new();
        let var = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let gateway = [var(BASE_URL, "http://gw"), var("ANTHROPIC_AUTH_TOKEN", "t")];
        assert!(behind_gateway(&none, &gateway));
        let keeper = [var("ANTHROPIC_API_KEY", crate::keeper::PLACEHOLDER), var(BASE_URL, "http://127.0.0.1/grant")];
        assert!(!behind_gateway(&none, &keeper));
        // Another provider's key on the keeper leaves Anthropic's own gateway counted.
        let other = [var("OPENAI_API_KEY", crate::keeper::PLACEHOLDER), gateway[0].clone(), gateway[1].clone()];
        assert!(behind_gateway(&none, &other));
    }

    #[test]
    fn a_quota_notice_in_a_refusal_fails_the_job_as_a_usage_limit() {
        let refusal = json!({"stopReason": "refusal"});
        let error = reply(Ok(refusal.clone()), "Usage Limit Reached\nYou have reached your current quota.".into())
            .expect_err("a usage limit");
        let rpc = error.downcast_ref::<RpcError>().expect("an RpcError");
        assert_eq!(rpc.kind.as_deref(), Some("usage_limit_exceeded"));
        assert_eq!(
            reply(Ok(refusal), "I can't help with that.".into()).ok().as_deref(),
            Some("I can't help with that.")
        );
        let done = json!({"stopReason": "end_turn"});
        assert_eq!(reply(Ok(done), "Usage Limit Reached".into()).ok().as_deref(), Some("Usage Limit Reached"));
    }
}
