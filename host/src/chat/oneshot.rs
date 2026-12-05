//! Background jobs on the bot's own harness (dreaming, automatic naming, call titles): one prompt to a throwaway
//! agent.

use crate::agent::bot::{Adapter, Instructions};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};
use codync_agent::acp::{self, Acp, Incoming};
use codync_agent::events::{Event, Update};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_mins(3);
const DELETE_TIMEOUT: Duration = Duration::from_secs(10);

/// The job stopped because its bot was paused: it spent nothing, and its caller's own pause check could not see a
/// pause that landed since (before the agent started, or while it and its session were being set up).
#[derive(Debug)]
pub struct Paused;

impl std::fmt::Display for Paused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the bot is paused")
    }
}

impl std::error::Error for Paused {}

/// Whether the throwaway agent may use tools. A side question (`chat::side`) must not, and only Claude's adapter
/// can be opened with none: a harness that can't is refused rather than run with its own tools.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tools {
    On,
    Off,
}

/// The harness has no way to open a session without tools (`Tools::Off`).
#[derive(Debug)]
pub struct ToolsCannotBeOff;

impl std::fmt::Display for ToolsCannotBeOff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("this agent can't run without tools")
    }
}

impl std::error::Error for ToolsCannotBeOff {}

/// Runs one prompt on a throwaway agent of the bot's harness and returns its reply.
/// Claude gets a real system prompt, no tools, no settings and no saved session; an agent with ACP
/// `systemPrompt` gets the instructions there, other harnesses inline. None of them may remember the job: an agent
/// that saves sessions and offers `session/delete` gets the job's deleted (Codex archives it), or it would show in
/// the user's own history (#346).
pub async fn one_shot(hub: &Arc<Hub>, cfg: &BotConfig, system: &str, user: &str) -> Result<String> {
    one_shot_with(hub, cfg, system, user, Tools::On).await
}

/// [`one_shot`], with `tools` saying whether the agent may use any: [`Tools::Off`] fails on a harness that can't
/// open a session without them, before that session is created.
pub async fn one_shot_with(hub: &Arc<Hub>, cfg: &BotConfig, system: &str, user: &str, tools: Tools) -> Result<String> {
    // Paused, or a pause transaction that has already closed admission: the job would spend, so it starts nothing at
    // all (not even the agent). The flag alone is not enough here: `Pause::block` closes admission first and saves
    // the flag after it has waited for a prompt write already in progress.
    if hub.paused(&cfg.id) || hub.pause.blocked(cfg.owner()) {
        return Err(Paused.into());
    }
    let cwd = crate::service::data_dir().join("background");
    tokio::fs::create_dir_all(&cwd).await?;
    let cwd = cwd.to_string_lossy().into_owned();
    let profile = cfg.login_profile.as_deref();
    if crate::agent::auth::launch_reads_vault(&hub.store, &cfg.backend, profile)? {
        crate::market::vault::unlock(hub.clone()).await?;
    }
    let (env, grants) = crate::agent::auth::launch_env(&hub.store, &cfg.backend, profile)?;
    let candidates = crate::agent::bot::launch_commands(cfg)?;
    let workspace = cwd.as_str();
    let mut conn = crate::agent::bot::start_first(hub, candidates, &env, |candidate, mut env, _| async move {
        let mut command = [candidate.resolve(|_| {}).await?.acp()];
        crate::agent::own_memory::turn_off(&cfg.backend, workspace, &mut env, &mut command).await;
        crate::agent::bot::start_agent(
            &cfg.backend,
            &command[0],
            workspace,
            &env,
            Duration::from_mins(1),
            crate::agent::bot::Background::Unreported,
        )
        .await
    })
    .await?;
    grants.held_by(&conn.acp);
    let acp = conn.acp.clone();
    // A harness without a way to turn tools off never gets the session: the job would run with its own tools.
    if tools == Tools::Off && conn.adapter() != Adapter::Claude {
        acp.kill().await;
        return Err(anyhow::Error::new(ToolsCannotBeOff));
    }
    let mut opened = None;
    let result = async {
        let mut params = json!({"cwd": cwd, "mcpServers": []});
        let text = match conn.instructions() {
            Instructions::ClaudeMeta => {
                params["_meta"] = json!({
                    "systemPrompt": system,
                    "claudeCode": {"options": {"tools": [], "persistSession": false, "settingSources": [], "model": "haiku"}},
                });
                user.to_owned()
            }
            Instructions::SystemPrompt => {
                params["systemPrompt"] = crate::agent::bot::system_prompt(system);
                user.to_owned()
            }
            Instructions::FirstMessage => format!("{system}\n\n---\n\n{user}"),
        };
        let res = acp.request("session/new", params).await?;
        let sid = res["sessionId"].as_str().ok_or_else(|| anyhow!("agent returned no sessionId"))?.to_owned();
        opened = Some(sid.clone());
        // Same model as the bot: the harness default may be another (local) model that
        // would load next to the bot's, or a cloud one the user kept these chats away from.
        if conn.adapter() != Adapter::Claude {
            crate::agent::bot::select_model(&acp, &res, &sid, cfg).await?;
        }
        // Unlocking the vault, starting the agent and opening its session take time, and a pause can land while they
        // do: this prompt would spend for a paused bot, so the check sits as late as it can -- reading the transition's
        // admission bit as well as the flag, since `Pause::block` closes admission before it saves the flag -- with no
        // await between the check and the write it guards. That narrows the window; it does not close it, and the job
        // never hears the pause afterwards: it runs on a connection of its own, outside the bot's actor, so a pause
        // saved after the check -- even one that lands while the write is still in flight -- leaves the job streaming
        // to its own timeout (`TIMEOUT`, three minutes). A turn's prompt write is admitted and waited for; this one is
        // not, which is the bounded spend a pause can miss. The follow-up is to subscribe a job to the pause notice and
        // send `session/cancel`, as a turn does.
        let prompt = async {
            if hub.paused(&cfg.id) || hub.pause.blocked(cfg.owner()) {
                return Err(Paused.into());
            }
            acp.session(&sid).prompt(json!([{"type": "text", "text": text}])).await?.response().await
        };
        tokio::pin!(prompt);
        let deadline = tokio::time::sleep(TIMEOUT);
        tokio::pin!(deadline);
        let mut out = String::new();
        let answer = loop {
            tokio::select! {
                r = &mut prompt => break r,
                inc = conn.rx.recv() => {
                    if !collect(inc, &mut out) {
                        bail!("the background job's agent exited");
                    }
                }
                () = &mut deadline => bail!("the background job timed out"),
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
    result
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
fn reply(answer: Result<serde_json::Value>, out: String) -> Result<String> {
    answer.and_then(acp::codebuddy::prompt_result).and_then(|result| acp::refusal::prompt_result(result, &out))?;
    Ok(out)
}

/// Keeps reply text; refuses anything the agent asks of us (a request dropped unanswered refuses itself). False once
/// the agent is gone.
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
