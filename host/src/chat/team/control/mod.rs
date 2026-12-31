//! Outside apps drive this computer's workers ([MCP access](../../../../../docs/features/mcp-access.md)): the worker
//! tools of the `codync` MCP server (threads, routines, workflows), for a coding agent's session here
//! (`codync-host mcp network`, with an app's token or without) and the user's cloud assistant alike. Each call is
//! one principal's ([`clients`]), admitted by its tool's class and level ([`access`]) before its handler runs; none
//! ever approves a request.

pub mod access;
pub mod calls;
mod capabilities;
pub mod clients;
mod runs;
mod schema;
pub mod tasks;
mod threads;

pub use access::Level;

use crate::chat::work;
use crate::hub::Hub;
use crate::store::BotConfig;
use access::{Admitted, Code, Refusal};
use anyhow::Result;
use clients::Principal;
use serde_json::{Value, json};
use std::sync::Arc;

/// What lives while the host runs: each principal's calls of the last minute.
#[derive(Default)]
pub struct Control {
    calls: calls::Calls,
    /// The cloud's task streams this computer pushes to.
    pub listens: tasks::Listens,
}

/// One admitted call.
pub struct Caller<'a> {
    pub principal: &'a Principal,
    /// Made only by `access::admit`: no handler runs for a call that didn't pass it.
    pub admitted: &'a Admitted,
    /// What the call asked to be held to itself (`accessLimit`).
    pub limit: Option<Level>,
}

impl Caller<'_> {
    /// The level it acts under, before any bot's row narrows it.
    pub fn ceiling(&self) -> Level {
        self.admitted.ceiling
    }

    /// The level it acts under on `cfg`'s threads (none: where no bot's row applies): the lesser of its ceiling and
    /// that bot's row, or the rows naming any agent.
    pub fn ceiling_in(&self, cfg: Option<&BotConfig>) -> Level {
        cfg.map_or_else(|| self.principal.level_anywhere(), |c| self.principal.level_in(c)).min(self.ceiling())
    }
}

fn invalid(why: impl Into<String>) -> anyhow::Error {
    Refusal::err(Code::InvalidRequest, why)
}

fn denied(why: impl Into<String>) -> anyhow::Error {
    Refusal::err(Code::CapabilityDenied, why)
}

/// The call's `field`, which it must have, as text.
fn text<'a>(args: &'a Value, field: &str) -> Result<&'a str> {
    args[field].as_str().filter(|t| !t.trim().is_empty()).ok_or_else(|| invalid(format!("`{field}` is required")))
}

/// The call's `field` as a level, if it names one; refused when it isn't one of the levels.
fn level_arg(args: &Value, field: &str) -> Result<Option<Level>> {
    match args[field].as_str() {
        None => Ok(None),
        Some(word) => Level::parse(word).map(Some).ok_or_else(|| invalid(format!("{field}: read, ask, auto or allow"))),
    }
}

/// The bots `p` may use ([`Principal::uses`]).
fn reachable(hub: &Hub, p: &Principal) -> Vec<BotConfig> {
    let rows = hub.store.bots().unwrap_or_default().into_iter().filter(|r| !r.deleted).map(|r| r.config);
    rows.filter(|c| p.uses(c)).collect()
}

/// The bot `id` names, if `p` may use it.
fn usable(hub: &Hub, p: &Principal, id: &str) -> Option<BotConfig> {
    let cfg = hub.store.bot(id).ok().flatten().filter(|r| !r.deleted)?.config;
    p.uses(&cfg).then_some(cfg)
}

/// [`usable`], or a refusal that says there is none.
fn named(hub: &Hub, p: &Principal, id: &str) -> Result<BotConfig> {
    usable(hub, p, id).ok_or_else(|| Refusal::err(Code::NotFound, "no such bot you may use"))
}

pub fn tools() -> Vec<Value> {
    schema::tools()
}

/// Whether a call of `tool` with `args` is one of the worker tools': `send_message` is by whom it goes to, a thread's
/// under the threads' rules, anyone else's under the messaging tools'.
pub fn has(tool: &str, args: &Value) -> bool {
    access::class(tool, args).is_some_and(|class| class != access::Class::Messages)
}

/// Runs worker tool `tool` for `principal`, after it is admitted, and keeps the call in the audit. For a client that
/// takes tasks (`shape`), work it starts is answered as a task ([`tasks`]).
pub async fn call(
    hub: &Arc<Hub>,
    principal: &Principal,
    tool: &str,
    args: &Value,
    shape: tasks::Shape,
) -> Result<Value> {
    let outcome = admitted(hub, principal, tool, args).await;
    // Every cloud assistant is filed under the one cloud row; `via` names which.
    let client = if principal.is_cloud() { clients::CLOUD } else { principal.id.as_str() };
    let who = json!({"client": client, "via": principal.via});
    // A poll that answered is no call to remember: only the calls that did something, and refusals, fill the audit.
    if !(access::follows_tasks(tool) && outcome.is_ok()) {
        keep(hub, who, principal.is_cloud(), tool, args, outcome.as_ref().err());
    }
    match shape {
        tasks::Shape::Task => tasks::of_result(hub, principal, tool, args, outcome?),
        tasks::Shape::Result => outcome,
    }
}

/// A call whose token was refused before it named an app (unknown, revoked or expired): kept in the audit and
/// analytics like any other, never with the token.
pub fn refused_token(hub: &Arc<Hub>, tool: &str, args: &Value, refusal: anyhow::Error) -> anyhow::Error {
    keep(hub, json!({"client": null, "via": null}), false, tool, args, Some(&refusal));
    refusal
}

/// Keeps a call (`who`: its `client` and `via`; `failure`: why it didn't go through) in the audit and sends its
/// `mcp_call`.
fn keep(hub: &Arc<Hub>, who: Value, cloud: bool, tool: &str, args: &Value, failure: Option<&anyhow::Error>) {
    let code = failure.and_then(|e| e.downcast_ref::<Refusal>()).map(|r| r.code);
    let word = match (failure, code) {
        (None, _) => "ok",
        (Some(_), Some(_)) => "refused",
        (Some(_), None) => "failed",
    };
    let class = access::class(tool, args).map(access::Class::word);
    let mut record = who;
    record["tool"] = tool.into();
    record["outcome"] = word.into();
    record["code"] = json!(code);
    record["at"] = crate::store::now_ms().into();
    calls::record(&hub.store, &record);
    let properties = json!({"tool": tool, "class": class, "outcome": word, "code": code, "cloud": cloud});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::McpCall,
        properties.as_object().cloned().unwrap_or_default(),
    );
}

async fn admitted(hub: &Arc<Hub>, principal: &Principal, tool: &str, args: &Value) -> Result<Value> {
    // Each session on this computer without a token counts its own calls, as it keeps its own `clientRequestId`s.
    let caller = principal.session.as_deref().map_or_else(|| principal.id.clone(), |s| format!("{}/{s}", principal.id));
    // Polling and following tasks count apart, so they never use up the calls that do something.
    let caller = if access::follows_tasks(tool) { format!("{caller}/tasks") } else { caller };
    hub.control.calls.take(&caller)?;
    let limit = level_arg(args, "accessLimit")?;
    let ceiling = access::ceiling(principal.approved, limit);
    let admitted = access::admit(tool, args, ceiling, &principal.scopes)?;
    let me = Caller { principal, admitted: &admitted, limit };
    match tool {
        "worker_capabilities" => capabilities::capabilities(hub, &me, args).await,
        "thread_list" => threads::list(hub, &me, args).await,
        "thread_launch" => threads::launch(hub, &me, args).await,
        work::SEND => threads::send(hub, &me, args).await,
        "thread_update" => threads::update(hub, &me, args).await,
        "thread_wait" => threads::wait(hub, &me, args).await,
        "thread_read" => threads::read(hub, &me, args),
        "thread_steer" => threads::steer(hub, &me, args).await,
        "thread_interrupt" => threads::interrupt(hub, &me, args),
        "thread_pending" => threads::pending(hub, &me, args).await,
        "routine_list" => runs::routines(hub, &me, args),
        "routine_run" => runs::run_routine(hub, &me, args).await,
        "workflow_list" => runs::workflows(hub),
        "workflow_run" => runs::run_workflow(hub, &me, args).await,
        "tasks_get" => tasks::get(hub, &me, args),
        "tasks_update" => tasks::update(hub, &me, args).await,
        "tasks_cancel" => tasks::cancel(hub, &me, args).await,
        "tasks_watch" => tasks::watch(hub, &me, args).await,
        "tasks_listen" => tasks::listen(hub, &me, args).await,
        _ => Err(Refusal::err(Code::NotFound, format!("unknown tool: {tool}"))),
    }
}
