//! Jobs on the bot's own harness, one prompt to a throwaway agent: Codync's background jobs (dreaming, automatic
//! naming, call titles), and side questions (`chat::side`), which run in the bot's own permission mode inside the OS
//! sandbox and ask the user about what that mode asks about ([`crate::chat::side::cards`]).

use crate::agent::bot::{Adapter, Asks, Instructions, Pick, Picked, TurnedDown, pick};
use crate::agent::fallback::jobs::{Answer, Jobs, Unfit};
use crate::analytics::{TurboLaunch, TurboRefusal, TurboWork, turbo_launch};
use crate::chat::side::cards::{Outcome, Waiting};
use crate::hub::Hub;
use crate::sandbox::Profile;
use crate::store::BotConfig;
use anyhow::{Context as _, Result, bail};
use codync_agent::acp::{self, Acp, Incoming};
use codync_agent::events::{Event, Update};
use codync_agent::modes::{Modes, Switch};
use codync_agent::project_mcp::JobSettings;
use codync_network::Access;
use serde_json::{Value, json};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// How long the agent may take for each request of a job, not counting the time a side question's card waits on the
/// user.
const TIMEOUT: Duration = Duration::from_mins(3);
const DELETE_TIMEOUT: Duration = Duration::from_secs(10);

/// What a job is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    /// Codync's own, on the model given, in an empty folder of Codync's: everything the agent asks is refused.
    Background(JobModel),
    /// A side question under this sandbox profile ([`Profile::Off`] only for the unit tests' fixture agent): in the
    /// bot's folder and its permission mode, on the cheapest model, under a ceiling no freer than this; what it asks
    /// becomes a card.
    Side(Profile, Access),
}

/// Runs one prompt on a throwaway agent of the bot's harness and returns its reply.
/// Claude gets a real system prompt, no tools, no settings and no saved session; an agent with ACP
/// `systemPrompt` gets the instructions there, other harnesses inline. None of them may remember the job: an agent
/// that saves sessions and offers `session/delete` gets the job's deleted (Codex archives it), or it would show in
/// the user's own history (#346).
///
/// It runs down `jobs`, the bot's fallback chain for it, as every agent Codync starts does
/// (`docs/features/agent-fallback.md`), on each agent the same way: nothing it asks for is allowed, nothing is kept,
/// and it runs in the bot's sandbox.
pub async fn one_shot(hub: &Arc<Hub>, jobs: &Jobs, system: &str, user: &str) -> Result<Answer> {
    let attempt = |cfg, model| async move { job(hub, &cfg, system, user, Job::Background(model)).await };
    jobs.run(hub, attempt).await
}

/// A side question (`chat::side`) on the first of `jobs` that can answer: in the bot's folder and its own permission
/// mode, inside the OS sandbox under the profile `profile` gives for that agent, with no MCP servers and nothing kept.
/// What its mode asks about is a card the user answers. No agent works freer than the bot's chat was held to when the
/// question came: one that can't be held so is passed over ([`Unfit`]).
pub async fn side(
    hub: &Arc<Hub>,
    jobs: &Jobs,
    system: &str,
    user: &str,
    profile: impl Fn(&BotConfig) -> Result<Profile>,
) -> Result<Answer> {
    let ceiling = hub.ceilings.access(&jobs.chain().id);
    let attempt = |cfg: BotConfig, _| {
        let profile = profile(&cfg);
        async move { job(hub, &cfg, system, user, Job::Side(profile?, ceiling)).await }
    };
    jobs.run(hub, attempt).await
}

/// How a job ended without an answer from its agent, for analytics' `failure` (`analytics::turns::failure_kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobEnded {
    /// Its time ran out with nothing heard from the agent since the prompt (`job_hung`).
    Hung,
    /// Its time ran out while the agent was still working: it sent text, thoughts or tool calls (`job_timeout`).
    TimedOut,
    /// The agent's process went away before it answered (`job_exited`).
    Exited,
    /// A side question's: its bot's chat came under a stricter ceiling after its agent started (`job_held`), and it may
    /// never be freer than the chat.
    Held,
}

impl JobEnded {
    /// Its category in analytics.
    pub fn category(self) -> &'static str {
        match self {
            Self::Hung => "job_hung",
            Self::TimedOut => "job_timeout",
            Self::Exited => "job_exited",
            Self::Held => "job_held",
        }
    }
}

impl std::fmt::Display for JobEnded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Hung => "the background job timed out without a word from its agent",
            Self::TimedOut => "the background job timed out",
            Self::Exited => "the background job's agent exited",
            Self::Held => {
                "This bot's chat came under a stricter permission level while it ran, so it stopped. Ask it again."
            }
        })
    }
}

impl std::error::Error for JobEnded {}

/// Which model a background job runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobModel {
    /// The agent's cheapest (`codync_agent::models_chain::cheapest_model`): Claude's `haiku`, or behind a gateway,
    /// which may serve none (#772), the bot's. The other agents have none and run the bot's.
    Cheapest,
    /// The model and options the config names, as the bot's own runs (dreaming's picked one).
    AsSet,
}

async fn job(hub: &Arc<Hub>, cfg: &BotConfig, system: &str, user: &str, job: Job) -> Result<String> {
    let (model, profile, held_to) = match job {
        Job::Background(model) => (model, None, Access::Allow),
        Job::Side(profile, ceiling) => (JobModel::Cheapest, Some(profile), ceiling),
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
    crate::agent::auth::open_vault(hub, &cfg.backend, login).await?;
    let (mut env, grants) = crate::agent::auth::launch_env(&hub.store, &cfg.backend, login)?;
    // A background job of a bot in Codync's sandbox runs in it too, read only: it changes nothing but by its answer.
    let profile_held = match profile {
        Some(profile) => Some(profile),
        None => held(hub, cfg)?,
    };
    let ready = match profile_held.filter(|p| *p != Profile::Off) {
        Some(profile) => Some(crate::sandbox::ready(hub, profile, cfg, &mut env, None, &Arc::default()).await?),
        None => None,
    };
    let policy = ready.as_ref().map(|r| &r.policy);
    let candidates = crate::agent::bot::launch_commands(cfg).await?;
    let workspace = cwd.as_str();
    // What the bot's chat is held to, read once: a side question is launched and works under it, and a stricter one that
    // comes later stops it.
    let ceiling = crate::access::stricter(held_to, hub.ceilings.access(&cfg.id));
    let started = crate::agent::bot::start_first(hub, cfg, candidates, &env, |candidate, mut env, _| async move {
        let (mut cmd, server) = crate::agent::bot::resolve_candidate(cfg, candidate, &env, |_| {}).await?;
        // A side question runs in Turbo where its bot's chat does (its sandbox keeps it read only). A background job
        // never does: what it asks for is refused.
        let turbo = profile.is_some() && crate::agent::bot::add_turbo_flag(cfg, ceiling, server, &mut cmd);
        // The background folder is Codync's own and empty; the bot's own folder only once the user trusted it.
        let trusted = crate::agent::folder_trust::codync_owned(std::path::Path::new(workspace))
            || crate::agent::folder_trust::trusts(&hub.store, cfg);
        if server != codync_agent::backends::Server::Custom && trusted {
            codync_agent::trust::add_flag(&cfg.backend, &mut cmd);
        }
        let mut command = [cmd.acp()];
        if profile.is_some() {
            // The bot's folder is the user's: its settings there stay as they are.
            codync_agent::own_memory::turn_off(&cfg.backend, &mut env, &mut command);
        } else {
            crate::agent::own_memory::turn_off(&cfg.backend, workspace, &mut env, &mut command).await;
        }
        crate::agent::own_servers::apply(cfg, workspace, &mut env, &mut command).await?;
        if let Some(policy) = policy {
            command[0] = crate::sandbox::wrap_command(&std::env::current_exe()?, &command[0], policy, &mut env)?;
        }
        let started = crate::agent::bot::start_agent(
            &cfg.backend,
            server,
            &command[0],
            workspace,
            &env,
            Duration::from_mins(1),
            crate::agent::bot::Background::Unreported,
        )
        .await;
        crate::agent::bot::turbo_launched(hub, TurboWork::Side, turbo, started)
    })
    .await;
    let mut conn = match started {
        Ok(conn) => conn,
        Err(error) => {
            if let Some(ready) = ready {
                crate::sandbox::restore(hub, cfg, ready.locks, crate::sandbox::Ran::Side).await;
            }
            return Err(error);
        }
    };
    if let (Some(_), Some(profile)) = (&ready, profile) {
        crate::analytics::sandbox_started(hub, profile, &cfg.backend);
    }
    grants.held_by(&conn.acp);
    let acp = conn.acp.clone();
    let (turbo, adapter, instructions) = (conn.turbo, conn.adapter(), conn.instructions());
    let mut opened = None;
    let work = async {
        let mut talk = Talk {
            cfg,
            acp: acp.clone(),
            adapter_name: conn.adapter_name().map(str::to_owned),
            // A background job asks nobody.
            cards: profile.map(|_| Waiting::new(hub)),
            out: String::new(),
            pending_limit: None,
            rx: &mut conn.rx,
        };
        let mut params = json!({"cwd": cwd, "mcpServers": []});
        let (text, gateway) = match instructions {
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
        let res = talk.request("session/new", params).await?;
        let sid = res["sessionId"].as_str().ok_or_else(crate::agent::bot::StartFailure::no_session)?.to_owned();
        opened = Some(sid.clone());
        // Same model as the bot: the harness default may be another (local) model that
        // would load next to the bot's, or a cloud one the user kept these chats away from;
        // also Claude's behind a gateway, which may serve no cheapest model (#772), and one the config names.
        // A model the agent no longer lists gives way to its default, as the bot's own turn does (`model_refused`); the
        // turn, not a job, clears the stored model.
        let session = if adapter != Adapter::Claude || gateway || matches!(model, JobModel::AsSet) {
            let (session, picked) = crate::agent::bot::select_or_default(&mut talk, &res, &sid, cfg, true).await?;
            if let Picked::Kept { wanted, .. } = picked {
                bail!("You turned down the switch to {wanted}, so the question wasn't answered.");
            }
            session
        } else {
            res
        };
        // A side question works in the mode the bot's chat would.
        if profile.is_some() {
            bots_mode(hub, &mut talk, turbo, ceiling, &sid, &session).await?;
        }
        let on = acp::models::current(&session).or_else(|| cfg.model.clone());
        let prompt =
            async { acp.session(&sid).prompt(json!([{"type": "text", "text": text}])).await?.response().await };
        let answer = talk.answer(prompt).await?;
        let reply = reply(answer, talk.out, talk.pending_limit);
        crate::agent::auth::prompt_result(hub, cfg, workspace, reply, on.as_deref()).await
    };
    // The ceiling first: once a stricter one came, the agent is given nothing more.
    let result = tokio::select! {
        biased;
        () = hub.ceilings.stricter_than(&cfg.id, ceiling), if profile.is_some() => Err(ceiling_came(hub, turbo)),
        result = work => result,
    };
    if let Some(sid) = opened.filter(|_| conn.deletes_sessions() && adapter != Adapter::Claude) {
        forget(&acp, &cfg.id, &sid).await;
    }
    acp.kill().await;
    if let Some(ready) = ready {
        crate::sandbox::restore(hub, cfg, ready.locks, crate::sandbox::Ran::Side).await;
    }
    result
}

/// A job's talk with its agent, one request after the other.
struct Talk<'a> {
    cfg: &'a BotConfig,
    acp: Arc<Acp>,
    adapter_name: Option<String>,
    rx: &'a mut mpsc::UnboundedReceiver<Incoming>,
    /// What a side question's agent asks before it answers; a background job's is refused.
    cards: Option<Waiting>,
    /// The text that came with the last answer, and the limit notice it ended in.
    out: String,
    pending_limit: Option<acp::refusal::LimitNotice>,
}

impl Asks for Talk<'_> {
    async fn request(&mut self, method: &'static str, params: Value) -> Result<Value> {
        let acp = self.acp.clone();
        self.answer(acp.request(method, params)).await?
    }
}

impl Talk<'_> {
    /// The agent's answer to `request`. Fails where it gives none: it exited, had [`TIMEOUT`] for it, or its card to the
    /// user expired.
    async fn answer(&mut self, request: impl Future<Output = Result<Value>>) -> Result<Result<Value>> {
        self.out.clear();
        self.pending_limit = None;
        // One that runs out of time in silence hung, any other was slow.
        let mut heard = false;
        let mut turned_down = false;
        let mut request = pin!(request);
        let mut deadline = pin!(tokio::time::sleep(TIMEOUT));
        let answer = loop {
            let card_waits = self.cards.as_ref().is_some_and(Waiting::any);
            tokio::select! {
                answer = &mut request => break answer,
                outcome = next_card(self.cards.as_mut(), &self.cfg.backend) => match outcome {
                    Outcome::Answered { allowed } => {
                        turned_down |= !allowed;
                        // The agent goes on: it has its whole time again.
                        deadline.as_mut().reset(tokio::time::Instant::now() + TIMEOUT);
                    }
                    Outcome::Expired { title } => bail!(crate::chat::side::cards::Expired { title }),
                },
                inc = self.rx.recv() => {
                    heard |= matches!(inc, Some(Incoming::Update(_)));
                    self.hear(inc)?;
                }
                // The agent's time stops while the user decides on a card.
                () = &mut deadline, if !card_waits => bail!(if heard { JobEnded::TimedOut } else { JobEnded::Hung }),
            }
        };
        // Text sent just before the answer is still queued; the refusal check reads it too.
        while let Ok(inc) = self.rx.try_recv() {
            self.collect(Some(inc));
        }
        Ok(match answer {
            Err(error) if turned_down => Err(error.context(TurnedDown)),
            answer => answer,
        })
    }

    /// Hears what the agent says before it answers.
    fn hear(&mut self, inc: Option<Incoming>) -> Result<()> {
        let inc = match (inc, &mut self.cards) {
            (Some(Incoming::Request(request)), Some(cards)) => match request.permission() {
                Some(permission) => return cards.ask(self.cfg, request, &permission),
                None => Some(Incoming::Request(request)),
            },
            (Some(Incoming::Update(update)), Some(cards)) => {
                cards.hear(&update.event);
                Some(Incoming::Update(update))
            }
            (inc, _) => inc,
        };
        anyhow::ensure!(self.collect(inc), JobEnded::Exited);
        Ok(())
    }

    fn collect(&mut self, inc: Option<Incoming>) -> bool {
        collect(inc, &self.cfg.backend, self.adapter_name.as_deref(), &mut self.out, &mut self.pending_limit)
    }
}

/// The sandbox a background job of `cfg`'s bot runs in: none unless the user turned Codync's on for it.
fn held(hub: &Hub, cfg: &BotConfig) -> Result<Option<Profile>> {
    if crate::sandbox::setting_of(&hub.store, cfg).hold != crate::sandbox::Hold::Codync {
        return Ok(None);
    }
    if let Some(gap) = codync_agent::footprint::sandbox_gap(&cfg.backend) {
        bail!(Unfit(format!("this bot's sandbox can't hold the job's agent: {gap}")));
    }
    Ok(Some(Profile::SideReadOnly))
}

/// The next card of a side question's `cards` the user answers or lets expire; never for a job without cards.
async fn next_card(cards: Option<&mut Waiting>, agent: &str) -> Outcome {
    match cards {
        Some(cards) => cards.next(agent).await,
        None => std::future::pending().await,
    }
}

/// Puts side question session `sid` (listed as `session`) in the mode the bot's own chat works in under `ceiling`, by the
/// same choice ([`pick`]), so it is never freer than the chat (`turbo`: its agent was launched with the flag):
/// - Turbo where its agent was launched with the flag, which leaves nothing to ask;
/// - under a ceiling, the mode no freer than it, whatever the bot's;
/// - else the agent's own mode of the bot's, or its stand-in, never a freer one (Turbo's too, where no official CLI
///   carries the flag). Codync's own Approve automatically isn't one: it stays in the mode it opened in.
///
/// What that mode asks about is a card the user answers.
async fn bots_mode(
    hub: &Hub,
    talk: &mut Talk<'_>,
    turbo: bool,
    ceiling: Access,
    sid: &str,
    session: &Value,
) -> Result<()> {
    let cfg = talk.cfg;
    let modes = Modes::from_session(session, &cfg.backend);
    let agent = || crate::agent::fallback::name(&cfg.backend);
    let mode = match pick(cfg, ceiling, turbo, modes.as_ref()) {
        Pick::Turbo => return Ok(()),
        // Not reached: the flag is only given under a ceiling that allows it, and that is `ceiling`. It fails closed.
        Pick::TurboRefused => return Err(ceiling_came(hub, turbo)),
        Pick::Under(mode) => mode,
        Pick::NoneCareful => {
            crate::analytics::network_failed(hub, crate::analytics::NetworkStage::Ceiling);
            bail!(Unfit(format!(
                "{} has no mode careful enough for the level this bot's chat is held to, so it didn't answer.",
                agent()
            )));
        }
        Pick::Own { switch, turbo_unflagged } => {
            if turbo_unflagged {
                turbo_launch(hub, TurboWork::Side, TurboLaunch::Refused(TurboRefusal::CliUnavailable));
            }
            match switch {
                Switch::Stay => return Ok(()),
                Switch::To(mode) | Switch::StandIn(mode) => mode,
                Switch::Missing => bail!(Unfit(format!(
                    "{} doesn't have {}, the mode this bot works in, so it didn't answer.",
                    agent(),
                    cfg.mode.as_deref().unwrap_or_default()
                ))),
            }
        }
    };
    let listed = modes.as_ref();
    if listed.and_then(|m| m.current.as_deref()) == Some(mode.id.as_str()) {
        return Ok(());
    }
    let (method, params) = crate::agent::bot::mode_request(sid, listed.and_then(|m| m.config_id.as_deref()), &mode.id);
    talk.request(method, params).await.with_context(|| format!("couldn't switch the agent to {}", mode.name))?;
    Ok(())
}

/// The error that stops a side question whose bot's chat came under a stricter ceiling after its agent started, reported
/// as a refused launch where that agent has Turbo's flag (`turbo`): neither the flag nor what a freer mode already does
/// can be taken back.
fn ceiling_came(hub: &Hub, turbo: bool) -> anyhow::Error {
    if turbo {
        turbo_launch(hub, TurboWork::Side, TurboLaunch::Refused(TurboRefusal::CeilingBoundary));
    }
    JobEnded::Held.into()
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
    let settings = login_settings(hub, cfg).await?;
    let gateway = behind_gateway(&settings.env, launch_env);
    let model = job_model(job, gateway, settings.model, cfg.model.as_deref());
    let mut meta = if side {
        acp::claude::side_meta(system, settings.env, model)
    } else {
        acp::claude::job_meta(system, settings.env, model)
    };
    crate::agent::own_servers::claude_options(cfg, &mut meta["claudeCode"]["options"]);
    Ok((meta, gateway))
}

/// What a job on `cfg`'s Claude login takes from its `settings.json`.
async fn login_settings(hub: &Arc<Hub>, cfg: &BotConfig) -> Result<JobSettings> {
    let (hub, bot) = (hub.clone(), cfg.clone());
    let read = move || {
        let home = crate::agent::project_settings::claude_home(&hub.store, &bot);
        home.map(|home| home.job_settings()).unwrap_or_default()
    };
    Ok(tokio::task::spawn_blocking(read).await?)
}

/// Whether a job on `cfg`'s agent will go to a gateway ([`behind_gateway`]), and so run on the bot's model: known before
/// it starts, for what holds that model back (`fallback::jobs::Gateways`).
pub async fn to_gateway(hub: &Arc<Hub>, cfg: &BotConfig) -> Result<bool> {
    if codync_agent::backends::agent_id(&cfg.backend) != "claude" {
        return Ok(false);
    }
    let login = cfg.login_profile.as_deref();
    crate::agent::auth::open_vault(hub, &cfg.backend, login).await?;
    // Its grants end here: the job takes its own.
    let (env, _) = crate::agent::auth::launch_env(&hub.store, &cfg.backend, login)?;
    Ok(behind_gateway(&login_settings(hub, cfg).await?.env, &env))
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

/// The job's reply `out`, or the error its prompt `answer` ended in: also a refusal that carried `CodeBuddy`'s error,
/// streamed a limit notice (`acp::refusal`), or an Antigravity `end_turn` right after its `"\n⚠ <limit>\n"` chunk.
fn reply(answer: Result<Value>, mut out: String, pending_limit: Option<acp::refusal::LimitNotice>) -> Result<String> {
    answer.and_then(acp::codebuddy::prompt_result).and_then(|result| match pending_limit {
        Some(notice) => acp::refusal::end_turn_limit_result(result, notice).map(|(result, raw)| {
            out.push_str(&raw);
            result
        }),
        None => acp::refusal::prompt_result(result, &out),
    })?;
    Ok(out)
}

/// Keeps reply text; refuses anything else the agent asks of us (a request dropped unanswered refuses itself): a
/// side question's permission requests are cards instead (`job`). False once the agent is gone.
fn collect(
    inc: Option<Incoming>,
    backend: &str,
    adapter: Option<&str>,
    out: &mut String,
    pending_limit: &mut Option<acp::refusal::LimitNotice>,
) -> bool {
    match inc {
        None | Some(Incoming::Closed { .. }) => false,
        Some(Incoming::Update(Update { event: Event::Text { text, .. }, .. })) => {
            if let Some(limit) = acp::refusal::antigravity_limit_chunk(backend, adapter, &text) {
                if let Some(prev) = pending_limit.replace(limit) {
                    out.push_str(&prev.raw);
                }
                return true;
            }
            if let Some(prev) = pending_limit.take() {
                out.push_str(&prev.raw);
            }
            out.push_str(&text);
            true
        }
        Some(Incoming::Update(Update {
            event: Event::Thought { .. } | Event::ToolStarted(_) | Event::ToolUpdated(_),
            ..
        })) => {
            if let Some(prev) = pending_limit.take() {
                out.push_str(&prev.raw);
            }
            true
        }
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_agent::acp::RpcError;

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
        let error =
            reply(Ok(refusal.clone()), "Usage Limit Reached\nYou have reached your current quota.".into(), None)
                .expect_err("a usage limit");
        let rpc = error.downcast_ref::<RpcError>().expect("an RpcError");
        assert_eq!(rpc.kind.as_deref(), Some("usage_limit_exceeded"));
        assert_eq!(
            reply(Ok(refusal), "I can't help with that.".into(), None).ok().as_deref(),
            Some("I can't help with that.")
        );
        let done = json!({"stopReason": "end_turn"});
        assert_eq!(
            reply(Ok(done.clone()), "Usage Limit Reached".into(), None).ok().as_deref(),
            Some("Usage Limit Reached")
        );

        // Antigravity's `end_turn` right after `"\n⚠ Individual quota reached..."` fails the job instead of returning it.
        let mut out = String::new();
        let mut pending = None;
        let chunk = "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n";
        let update = |text: &str| {
            Some(Incoming::Update(Update::parse(&json!({
                "sessionId": "s1",
                "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}},
            }))))
        };
        assert!(collect(update(chunk), "antigravity", None, &mut out, &mut pending));
        let error = reply(Ok(done.clone()), out, pending).expect_err("end_turn quota notice fails");
        let rpc = error.downcast_ref::<RpcError>().expect("an RpcError");
        assert_eq!(rpc.kind.as_deref(), Some("usage_limit_exceeded"));

        // If prose follows the chunk, it stays ordinary reply text.
        let mut out = String::new();
        let mut pending = None;
        assert!(collect(update(chunk), "antigravity", None, &mut out, &mut pending));
        assert!(collect(update("That was the error."), "antigravity", None, &mut out, &mut pending));
        let text = reply(Ok(done), out, pending).expect("prose followed");
        assert!(text.contains("Individual quota reached") && text.ends_with("That was the error."), "{text}");
    }

    /// A host with `cfg` saved, in `dir`.
    fn hub(dir: &std::path::Path, cfg: &BotConfig) -> Arc<Hub> {
        let store = crate::store::Store::open(&dir.join("test.db")).expect("store");
        store.save_bot(cfg).expect("saved");
        Hub::new(
            store,
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(dir).expect("identity"),
            "test-token".into(),
            19222,
        )
    }

    /// A job on a model its agent no longer offers runs on the agent's default, as the bot's own turn does, instead of
    /// failing every time (dreaming's `no_model`: every run failed until the user picked another model).
    #[tokio::test]
    async fn a_job_on_a_model_the_agent_no_longer_offers_runs_on_its_default() {
        let dir = std::env::temp_dir().join(format!("codync-oneshot-model-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let agent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/refusing_model_agent.py");
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "B", "backend": "custom", "cwd": dir, "notify": false,
            "command": codync_agent::shell::python(&agent), "model": "gone-model",
        }))
        .expect("bot");
        let hub = hub(&dir, &cfg);
        for model in [JobModel::Cheapest, JobModel::AsSet] {
            let reply = job(&hub, &cfg, "Sum it up.", "hello", Job::Background(model)).await.expect("answered");
            assert_eq!(reply, "on current-a", "{model:?}");
        }
        assert_eq!(hub.store.bot("b").expect("read").expect("bot").config.model.as_deref(), Some("gone-model"));
        std::fs::remove_dir_all(dir).ok();
    }

    /// What a job asks for before its prompt had no limit, so one whose agent didn't answer never ended (#1844).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_job_whose_agent_never_opens_its_session_ends_as_hung() {
        let dir = std::env::temp_dir().join(format!("codync-oneshot-silent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("silent"), "").expect("its agent never answers a switch");
        let agent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/switch_asking_agent.py");
        let command = format!("{} {}", codync_agent::shell::python(&agent), dir.display());
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "B", "backend": "custom", "cwd": dir, "notify": false, "command": command, "model": "big",
        }))
        .expect("bot");
        let hub = hub(&dir, &cfg);
        let job = job(&hub, &cfg, "Sum it up.", "hello", Job::Background(JobModel::AsSet));
        tokio::pin!(job);
        let asked = async {
            let requests = dir.join("requests.jsonl");
            while !std::fs::read_to_string(&requests).unwrap_or_default().contains("session/set_config_option") {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            ended = &mut job => panic!("before its agent had the switch: {ended:?}"),
            () = asked => {}
        }
        tokio::time::pause();
        let ended = tokio::time::timeout(Duration::from_hours(1), job).await.expect("it ends by itself");
        tokio::time::resume();
        let error = ended.expect_err("it got no answer");
        assert_eq!(error.downcast_ref::<JobEnded>(), Some(&JobEnded::Hung), "{error:#}");
        std::fs::remove_dir_all(dir).ok();
    }

    /// A background job works in Codync's own folder, where `OpenCode` reads none of the configs of the bot's folder: a
    /// variable only those read is not what its refused provider lacked.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_refused_background_job_names_no_variable_of_a_config_it_never_read() {
        let dir = std::env::temp_dir().join(format!("codync-oneshot-refused-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let project = json!({"provider": {"gateway": {"options": {"apiKey": "{env:CODYNC_TEST_PROJECT_ONLY_KEY}"}}}});
        std::fs::write(dir.join("opencode.json"), project.to_string()).expect("write");
        let refused = json!({"code": -32000, "message": "Authentication required: provider authentication required"});
        std::fs::write(dir.join("own.error.json"), refused.to_string()).expect("write");
        let agent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/relay_agent.py");
        let command = format!("{} {}", codync_agent::shell::python(&agent), dir.join("own").display());
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "B", "backend": "opencode", "cwd": dir, "notify": false,
            "command": command, "model": "gateway/glm",
        }))
        .expect("bot");
        let hub = hub(&dir, &cfg);
        let job = job(&hub, &cfg, "Sum it up.", "hello", Job::Background(JobModel::AsSet)).await;
        let failure = job.expect_err("refused").to_string();
        assert!(failure.contains("The provider gateway refused the request."), "{failure}");
        std::fs::remove_dir_all(dir).ok();
    }
}
