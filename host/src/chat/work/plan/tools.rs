//! The `chat` server's plan tools: a plan thread's `save_plan` and `propose_start_work`, and the lead bot's
//! `open_plan`, which asks the user before a plan thread opens.

use super::start::{self, Part};
use super::{Kind, MAX_PLAN, Refused, refuse, tasks};
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane, now_ms};
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::sync::Arc;

pub const SAVE: &str = "save_plan";
pub const PROPOSE: &str = "propose_start_work";
pub const OPEN: &str = "open_plan";

/// The tools only a plan thread has.
pub const PLAN_ONLY: [&str; 2] = [SAVE, PROPOSE];

/// Everything a plan thread's `chat` server lists and answers; anything else (a tool added later too) is refused.
pub const IN_PLAN: [&str; 6] =
    [SAVE, PROPOSE, crate::chat::decision::TOOL, "list_artifacts", "dev_server_logs", "list_dev_servers"];

/// Whether `name` is one of the plan tools.
pub fn is_plan_tool(name: &str) -> bool {
    PLAN_ONLY.contains(&name) || name == OPEN
}

/// The most parts one plan starts as.
const MOST_PARTS: usize = 6;

pub fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": SAVE,
            "description": "Save the plan, as a new version the user sees beside this thread. The whole plan each time, in Markdown, starting with a # heading that names the work. Save early, then again after every change. This is the only place the plan lives: never write it to a file.",
            "inputSchema": {"type": "object", "properties": {
                "text": {"type": "string", "description": "The whole plan in Markdown: goal, decisions with reasons, steps, files, tests, what is out of scope."},
                "title": {"type": "string", "description": "A few words naming the plan; its first heading when left out."},
            }, "required": ["text"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        json!({
            "name": PROPOSE,
            "description": "Ask the user whether to start working on the latest saved plan: they get a card in this thread, and only their yes starts the work, in a new thread told the plan alone. Call it when the plan is saved and ready, or when the user says to start. It returns at once; don't wait for the answer. If they want changes, they will say what; if they answer Not yet, ask what's missing.",
            "inputSchema": {"type": "object", "properties": {
                "note": {"type": "string", "description": "One line for the card: what is ready, or what the user should know before starting."},
                "parts": {"type": "array", "maxItems": MOST_PARTS, "description": "Only when the work splits into independent pieces that can run as threads side by side: each gets the whole plan plus its part.",
                    "items": {"type": "object", "properties": {
                        "title": {"type": "string"},
                        "brief": {"type": "string", "description": "What this part does."},
                        "after": {"type": "string", "description": "The title of the part this one follows, in the same session, when it depends on it."},
                    }, "required": ["title", "brief"]}},
            }},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
        json!({
            "name": OPEN,
            "description": "Suggest planning a piece of work first, in a plan thread of its own, when it is big or unclear enough that the user should agree on a plan before anyone does it. The user gets a card in this chat asking whether to open it; only their yes opens it. The plan thread starts from this chat's last messages and the brief, reads and plans with the user, and never changes anything.",
            "inputSchema": {"type": "object", "properties": {
                "title": {"type": "string", "description": "A few words naming what to plan."},
                "brief": {"type": "string", "description": "What to plan: the goal, what you know, the user's words that matter."},
                "folder": {"type": "string", "description": "The full path of the folder to plan in; your default project when left out."},
            }, "required": ["title", "brief"]},
            "annotations": {"readOnlyHint": false, "idempotentHint": false},
        }),
    ]
}

/// A call to one of the plan tools by `bot` (the caller's id: a plan thread's for its own tools).
pub fn call(hub: &Arc<Hub>, bot: &str, name: &str, args: &Value) -> Result<Value> {
    let cfg = hub.store.bot(bot)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    match name {
        SAVE => save(hub, &cfg, args),
        PROPOSE => propose(hub, &cfg, args),
        OPEN => open(hub, &cfg, args),
        _ => bail!("unknown plan tool: {name}"),
    }
}

/// The owner bot and plan task of plan thread `cfg`; refused anywhere else.
fn plan_of(hub: &Hub, cfg: &BotConfig, tool: &str) -> Result<(String, tasks::Task)> {
    let task = cfg.plan.then(|| super::task_of(&hub.store, cfg)).flatten();
    let Some(task) = task.filter(|t| t.kind == Kind::Plan) else {
        bail!("{tool} works only in a plan thread");
    };
    Ok((cfg.owner().to_owned(), task))
}

/// `save_plan`: a new version, a row in the thread that opens it, and an open start card ends (it named an older one).
fn save(hub: &Arc<Hub>, cfg: &BotConfig, args: &Value) -> Result<Value> {
    let (bot, task) = plan_of(hub, cfg, SAVE)?;
    let text = args["text"].as_str().unwrap_or_default().trim();
    ensure!(!text.is_empty() && text.len() <= MAX_PLAN, "a plan is 1 to {MAX_PLAN} bytes of Markdown");
    let heading = text.lines().find_map(|l| l.trim().strip_prefix('#').map(|h| h.trim_start_matches('#').trim()));
    let title = args["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).or(heading).unwrap_or(&task.title);
    let title: String = title.chars().take(super::MAX_TITLE).collect();
    let plan = {
        let _g = hub.emit_lock.locked();
        hub.store.save_plan(&cfg.id, &title, text, now_ms())?
    };
    let data = json!({"text": format!("Plan saved · v{} · {title}", plan.version), "planDoc": {"version": plan.version, "title": title}});
    hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.live_turn(&cfg.id), &data);
    if let Some(card) = task.start_card.as_deref() {
        start::supersede(hub, &bot, &task.id, card);
    }
    let size = match text.len() {
        0..2_000 => "small",
        2_000..10_000 => "medium",
        _ => "large",
    };
    // Which agent saved it: Antigravity's plan threads never saved before 2.63.0.
    let agent = codync_agent::backends::agent_id(&cfg.backend);
    let properties = json!({"version": plan.version, "size": size, "agent": agent});
    analytics::capture(hub, Event::PlanSaved, properties.as_object().cloned().unwrap_or_default());
    hub.emit_bot(&bot);
    Ok(json!({"version": plan.version}))
}

/// `propose_start_work`: the start card for the latest version, in the plan thread.
fn propose(hub: &Arc<Hub>, cfg: &BotConfig, args: &Value) -> Result<Value> {
    let (bot, task) = plan_of(hub, cfg, PROPOSE)?;
    let plan = hub.store.plan(&cfg.id, None)?.ok_or_else(|| anyhow!("save the plan with save_plan first"))?;
    if let Some(card) = super::open_start_card(&hub.store, &task) {
        let reason = proposal_refusal_reason(hub, &cfg.id, &bot, &task.id, &card.id);
        let properties = json!({"reason": reason});
        analytics::capture(hub, Event::PlanWorkProposalRefused, properties.as_object().cloned().unwrap_or_default());
        bail!("a start card is already open: wait for the user's answer");
    }
    let parts: Vec<Part> = match args.get("parts").filter(|p| !p.is_null()) {
        Some(parts) => serde_json::from_value(parts.clone()).map_err(|e| anyhow!("parts: {e}"))?,
        None => Vec::new(),
    };
    ensure!(parts.len() <= MOST_PARTS, "at most {MOST_PARTS} parts");
    ensure!(parts.len() != 1, "one part is the whole plan: leave parts out");
    ensure!(!start::parts_loop(&parts), "parts' `after` go round in a loop: each would wait on the other forever");
    let note = args["note"].as_str().map(str::trim).filter(|n| !n.is_empty());
    start::post_card(hub, &bot, &task, &plan, note, &parts)?;
    Ok(json!({"proposed": true, "version": plan.version}))
}

fn proposal_refusal_reason(hub: &Hub, thread: &str, bot: &str, task: &str, card: &str) -> &'static str {
    let runtime = hub.runtime(thread);
    if runtime.turn_runs()
        && runtime.lane.is_some_and(|lane| lane.chat == thread)
        && let Some(message) = runtime.message
        && hub
            .store
            .has_sent_plan_feedback_after(thread, hub.store.live_turn(thread), &message, card, bot, task)
            .unwrap_or(false)
    {
        "stale_card_after_feedback"
    } else {
        "card_open"
    }
}

/// `open_plan`: the lead bot asks the user, on a card in its chat, before a plan thread opens.
fn open(hub: &Arc<Hub>, cfg: &BotConfig, args: &Value) -> Result<Value> {
    if cfg.is_thread() || cfg.is_group() {
        bail!("{OPEN} works only in your own chat with the user");
    }
    if !cfg.lead {
        return Err(refuse(
            hub,
            Refused::NotLead,
            "Only the lead bot opens plan threads. Suggest the user type /plan <topic> instead.",
        ));
    }
    if hub.ceilings.holds(&cfg.id) {
        return Err(refuse(hub, Refused::Ceiling, &format!("{OPEN} isn't available in this turn")));
    }
    let title =
        args["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| anyhow!("title is required"))?;
    let brief =
        args["brief"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| anyhow!("brief is required"))?;
    ensure!(brief.len() <= super::MAX_BRIEF, "a brief is at most {} bytes", super::MAX_BRIEF);
    let folder = args["folder"].as_str().map(str::trim).filter(|f| !f.is_empty());
    ensure!(folder.is_none_or(|f| std::path::Path::new(f).is_dir()), "the folder must be a full path that exists");
    if super::live_plans(&tasks::load(&hub.store, &cfg.id)) >= super::PLAN_LIMIT {
        return Err(refuse(hub, Refused::Limit, &super::limit_message()));
    }
    // Refused before the user is asked: a yes would only end in the same refusal.
    let (run, opens_in) = super::new_plan(cfg, folder);
    let (profile, at) = (run.login_profile.as_deref(), super::At::Open);
    if let Err(error) = super::available(hub, &run.backend, profile, std::path::Path::new(&opens_in), at) {
        return Err(refuse(hub, Refused::Unavailable, &error.to_string()));
    }
    start::ask_open(hub, cfg, title, brief, folder)?;
    Ok(
        json!({"asked": true, "note": "The user sees a card asking whether to open this plan thread. If they say yes it opens on its own, and you hear of the plan again only when it becomes work. Don't ask again."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::hub::BotStatus;

    fn plan_thread() -> (Arc<Hub>, BotConfig) {
        let hub = hub();
        let cfg = BotConfig { notify: Some(false), ..bot("b1", "Mika", "/tmp") };
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some(cfg.id.clone()), plan: true, ..cfg.clone() };
        hub.store.save_bot(&cfg).unwrap();
        hub.store.save_bot(&thread).unwrap();
        let task = json!({"id": "p1", "kind": "plan", "title": "Login", "brief": "x", "status": "done",
            "order": 0, "createdAt": 0, "thread": thread.id, "source": {"kind": "user"}});
        hub.store.kv_set(&tasks::key(&cfg.id), &json!([task]).to_string()).unwrap();
        (hub, thread)
    }

    fn active_message(hub: &Hub, thread: &BotConfig, turn: i64, feedback: bool) {
        let lane = Lane::main(&thread.id);
        let mut data = json!({"text": "Make it simpler", "status": "sent"});
        if feedback {
            data["planFeedback"] = json!({"botId": thread.owner(), "taskId": "p1"});
        }
        let entry = hub.store.insert_entry(&lane, EntryKind::User, turn, &data).unwrap();
        hub.set_runtime(&thread.id, |r| {
            r.status = BotStatus::Working;
            r.lane = Some(lane);
            r.message = Some(entry.id);
        });
    }

    fn assert_refusal(hub: &Arc<Hub>, thread: &BotConfig, reason: &str) {
        let error = call(hub, &thread.id, PROPOSE, &json!({})).unwrap_err();
        assert_eq!(error.to_string(), "a start card is already open: wait for the user's answer");
        let proposals: Vec<_> = analytics::tests::drained(hub)
            .into_iter()
            .filter(|e| matches!(e["event"].as_str(), Some("plan_work_proposed" | "plan_work_proposal_refused")))
            .collect();
        assert_eq!(proposals.len(), 2);
        assert_eq!(proposals[0]["event"], "plan_work_proposed");
        assert_eq!(proposals[1]["event"], "plan_work_proposal_refused");
        assert_eq!(proposals[1]["properties"]["reason"], reason);
    }

    fn post_card(hub: &Arc<Hub>, thread: &BotConfig) {
        assert_eq!(call(hub, &thread.id, PROPOSE, &json!({})).unwrap(), json!({"proposed": true, "version": 1}));
    }

    #[test]
    fn proposing_again_without_marked_feedback_reports_an_open_card() {
        let (hub, thread) = plan_thread();
        let error = call(&hub, &thread.id, PROPOSE, &json!({})).unwrap_err();
        assert_eq!(error.to_string(), "save the plan with save_plan first");
        call(&hub, &thread.id, SAVE, &json!({"text": "# Login"})).unwrap();
        post_card(&hub, &thread);
        active_message(&hub, &thread, 1, false);
        assert_refusal(&hub, &thread, "card_open");
    }

    #[test]
    fn proposing_after_dispatched_feedback_reports_the_stale_open_card() {
        let (hub, thread) = plan_thread();
        call(&hub, &thread.id, SAVE, &json!({"text": "# Login"})).unwrap();
        post_card(&hub, &thread);
        active_message(&hub, &thread, 1, true);
        hub.store.insert_entry(&Lane::main(&thread.id), EntryKind::User, 2, &json!({"status": "queued"})).unwrap();
        assert_refusal(&hub, &thread, "stale_card_after_feedback");
    }

    #[test]
    fn a_card_posted_after_feedback_is_not_stale() {
        let (hub, thread) = plan_thread();
        active_message(&hub, &thread, 1, true);
        call(&hub, &thread.id, SAVE, &json!({"text": "# Login"})).unwrap();
        post_card(&hub, &thread);
        assert_refusal(&hub, &thread, "card_open");
    }

    #[test]
    fn feedback_from_an_earlier_turn_does_not_make_the_card_stale_in_this_turn() {
        let (hub, thread) = plan_thread();
        call(&hub, &thread.id, SAVE, &json!({"text": "# Login"})).unwrap();
        post_card(&hub, &thread);
        active_message(&hub, &thread, 1, true);
        active_message(&hub, &thread, 2, false);
        assert_refusal(&hub, &thread, "card_open");
    }
}
