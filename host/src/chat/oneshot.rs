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
    let mut conn = crate::agent::bot::start_first(candidates, &env, |candidate, mut env, _| async move {
        let mut cmd = candidate.resolve(|_| {}).await?;
        codync_agent::backends::prepare_launch_command(&cfg.backend, &mut cmd, &env);
        let mut command = [cmd.acp()];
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
        let prompt = async { acp.session(&sid).prompt(json!([{"type": "text", "text": text}])).await?.response().await };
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
    use codync_agent::acp::RpcError;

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
