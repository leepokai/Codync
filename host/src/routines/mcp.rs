//! The built-in `routines` MCP server, scoped to one bot: its tools and instructions.
use super::{Arc, Cancelled, Context, Hub, Result, Value, bail, json, required};

/// A routine tool call for `bot`. `caller`: the actor whose running turn made it, `bot` itself or a thread of its on a
/// routine run or another bot's request (`chat::work::acting_as`).
pub fn call(hub: &Arc<Hub>, bot: &str, caller: &str, name: &str, args: &Value) -> Result<Value> {
    match name {
        "list_routines" => Ok(match args["botId"].as_str().filter(|other| *other != bot) {
            Some(other) => hub.routines.list_followable(other),
            None => hub.routines.list(bot),
        }),
        "save_routine" => hub.routines.save(hub, bot, args),
        "set_routine_enabled" => hub.routines.set_enabled(
            &hub.store,
            bot,
            required(args, "id")?,
            args["enabled"].as_bool().context("enabled is required")?,
        ),
        "delete_routine" => hub.routines.remove(hub, bot, required(args, "id")?),
        "run_routine" => {
            let id = required(args, "id")?;
            if !hub.routines.owns(bot, id) {
                bail!(
                    "routine not found among yours: for another bot's routine, ask that bot with message_bot to run \
                     it with its own run_routine"
                );
            }
            hub.routines.enqueue(&hub.store, bot, id, json!({"source":"test"}), None, true)
        }
        "routine_webhook" => {
            hub.routines.credentials(hub, bot, required(args, "id")?, args["rotate"].as_bool().unwrap_or(false))
        }
        "save_progress" => hub.routines.save_progress(hub, bot, required(args, "id")?, required(args, "content")?),
        "read_progress" => hub.routines.progress(bot, required(args, "id")?),
        "follow_up" => hub.routines.follow_up(hub, bot, caller, args),
        "cancel_follow_up" => hub.routines.cancel_follow_up(hub, bot, required(args, "id")?, Cancelled::Bot),
        _ => bail!("unknown routine tool"),
    }
}

/// The `routines` server's instructions: what holds across its tools. How each one works is in its description,
/// read when it is used.
pub const INSTRUCTIONS: &str = "Persistent Codync routines for scheduled or event-driven work: use these tools, not \
operating-system cron or a background process of your own. Resolve the work, trigger and timezone from the conversation \
and ask only for what is missing or ambiguous; when the request is clear, save it without another confirmation. Use \
list_routines first to avoid duplicates, and keep unrelated triggers, enabled state and instructions when editing. Check \
that the tools, connector sign-ins and files a routine needs are there, and say what setup is missing rather than \
promising it will work. Report what save_routine returned (id, triggers, timezone, nextRunAt, enabled or paused), \
never success when a tool failed. Keep secrets out of routine instructions and summaries. You run only your own \
routines: for another bot's, ask that bot with message_bot. Coming back once later is follow_up, not a routine.";

/// The part of a bot's own instructions about coming back later, the one place its rules are written beside the
/// `follow_up` tool's description; a session whose instructions predate it hears it once (`context::Missing`). An
/// agent's own timers end with its process (which stops when idle), survive no restart and show nowhere, and a model
/// reaches for them first unless told.
pub const BRIEF: &str = "Coming back later: to look at something again later in your own chat with the user, set a follow-up with follow_up(minutes, note), for what won't tell you when it changes: the user asked you to check back at a time, or something outside Codync (a build, a deploy, a reply someone owes). Don't set one to wait for or check on a task you started for one of your threads: its report comes to you when it ends, and Codync's watchdog wakes you if it loops, keeps failing or stalls between tool calls. While answering another bot's request it isn't available, so say there that you can't check back. For recurring or standing work, save a routine with save_routine. Don't use your engine's own wake-ups, timers, loops, sleeps or cron for either: they end with its process, and the user can't see or cancel them.";

pub fn tools() -> Value {
    let id = json!({"type":"string"});
    let mut tools = vec![
        json!({"name":"list_routines","description":"List this bot's routines, their run history and the follow-ups still waiting. With botId (from list_bots), list another bot's routines read-only (id, name, triggers, no instructions or history) to find one to run after.","inputSchema":{"type":"object","properties":{"botId":{"type":"string","description":"Another bot's id, to look up the routine a new routine should run after"}}}}),
        json!({"name":"save_progress","description":"Replace a routine's progress note: where its runs stand and what is left, for the next run to pick up from. Send the whole note; it holds at most 2,000 tokens, so keep a position, not a list of everything done. An empty content clears it.","inputSchema":{"type":"object","properties":{"id":id,"content":{"type":"string"}},"required":["id","content"]}}),
        json!({"name":"read_progress","description":"Read a routine's progress note. A run's own prompt already carries it.","inputSchema":{"type":"object","properties":{"id":id},"required":["id"]}}),
        json!({"name":"follow_up","description":"Get one turn in your own chat with the user later, to look at something again: minutes from now (1 to 43200, 30 days) and a note saying what to check and why, written to make sense with nothing else to go on. For what won't tell you when it changes (the user asked you to check back, something outside Codync), not for a task you started: its report comes to you by itself and the watchdog wakes you if it loops, keeps failing or stalls between tool calls. It happens once. When it is due you get one turn in that chat that opens with the note: tell the user what they need to know, or reply exactly (pass) when there is nothing yet, and set another to keep watching. Never tell the user you will check back without setting one. Refused while answering another bot's request. Returns its id and atLocal, the time on this computer's clock.","inputSchema":{"type":"object","properties":{"minutes":{"type":"integer","minimum":1,"maximum":43200},"note":{"type":"string"}},"required":["minutes","note"]}}),
        json!({"name":"cancel_follow_up","description":"Drop a follow-up that hasn't happened yet.","inputSchema":{"type":"object","properties":{"id":id},"required":["id"]}}),
    ];
    tools.push(json!({"name":"save_routine","description":"Create or replace a routine. Omit id to create; include id to update. triggers is an OR list: interval {type:interval,seconds}; once {type:once,at:Unix milliseconds}; cron {type:cron,expression:five cron fields,timeZone:IANA zone}; webhook {type:webhook}; event {type:event,source:slack/github/origin/microsoftTeams/linear/sentry/pagerduty/email,event:event name or *,filters:field-to-value map}. For recurring clock schedules, minute and hour frequencies included, always use cron with an explicit IANA timezone, not interval; interval only where elapsed-duration semantics were asked for, and keep existing intervals when editing other fields (minimum one second). Cron steps reset within their field: */7 minutes is not an exact seven minutes across hours. Use once for a single dated run, never a yearly cron. External events require a configured webhook sender (routine_webhook). To run after another routine on any bot, use {type:event,source:routine,event:succeeded/failed/*,filters:{routineId,messageContains?,passed?:\"true\"/\"false\"}} without a webhook. Use list_routines with that bot's botId to find the upstream id. It triggers only after the upstream finishes for good. passed:\"false\" matches final failure or a reply other than (pass). Trigger data includes the upstream id, name, result text and error. Loops are refused. A run works locally in a session of its own while the host runs and is awake; its result appears in your chat with the user, and (pass) stays silent. Each run starts fresh: its prompt opens with the routine's progress note and says how to replace it (save_progress). A run that fails before using a tool that changes anything is retried 1, 5 and 15 minutes later; one that already acted is left for the user to retry from its failure notice.","inputSchema":{"type":"object","properties":{"id":id,"name":{"type":"string"},"instruction":{"type":"string"},"enabled":{"type":"boolean"},"timeoutSeconds":{"type":"integer","minimum":1,"maximum":86400},"folder":{"type":"string","description":"Full path of an existing folder its runs work in, each in a thread of its own; empty for your own folder. Omit to keep it."},"triggers":{"type":"array","items":{"type":"object"}}},"required":["name","instruction","triggers"]}}));
    for (name, description) in [
        ("set_routine_enabled", "Pause or resume a routine; enabled boolean is required."),
        ("delete_routine", "Delete a routine and cancel pending runs."),
        (
            "run_routine",
            "Run one of your routines for real now, a paused one too, side effects included (after its run under way, if one is): when the user or another bot asks for a test or immediate run, not to check a schedule.",
        ),
        (
            "routine_webhook",
            "Get the routine's webhook: its public url (through the Codync cloud; null when the cloud is off, then only localUrl on this computer works), localUrl and per-routine key. Senders POST with Authorization: Bearer <key>; for GitHub, set the webhook's content type to application/json and its secret to the key (deliveries are verified by X-Hub-Signature-256) and they become events {source:github, event:<event>.<action>, repo, sender, text, url, payload} that event triggers can filter. Deliveries made while the computer is offline wait up to 72 hours in the cloud, which sees their contents (not end-to-end encrypted). rotate:true replaces the key; the old one stops working at once. This doesn't register a provider subscription: set that up with the user, and report the webhook as awaiting connection until a real delivery arrived.",
        ),
    ] {
        let required = if name == "set_routine_enabled" { vec!["id", "enabled"] } else { vec!["id"] };
        let mut properties = json!({"id": id});
        match name {
            "set_routine_enabled" => properties["enabled"] = json!({"type":"boolean"}),
            "routine_webhook" => properties["rotate"] = json!({"type":"boolean"}),
            _ => {}
        }
        tools.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required}}));
    }
    json!(tools)
}
