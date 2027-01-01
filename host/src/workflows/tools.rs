//! Local callers can run workflows on this computer and edit their own.

use super::graph::{self, BotState};
use super::model::{Graph, Node, NodeKind, TriggerKind, default_graph, field_str};
use super::service::{Workflows, count_refusal};
use super::store;
use crate::actions::{Ask, Gate, Kind};
use crate::chat::own_action::{MAX_CARD_DETAIL, OwnAction};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

pub const INSTRUCTIONS: &str = "Local bots and ordinary local threads can use list_workflows and run_workflow directly on this computer. A runOnly entry is available to run, not to read or edit. Use its id directly. The result returns to the caller. Do not relaunch a run to check progress. The caller's normal approval mode and each approval step still apply. read_workflow and save_workflow manage only your own workflows. A new workflow starts enabled. A named agent() call can use only your own bot. An agent() without a bot needs the user to set a local starter for this revision. Use list_workflows and read_workflow before changing one. save_workflow sends the whole script and the revision you read; a conflict means someone else saved first, so read it again. A save changes the next run, not the one already going. Do not put webhook secrets in the script. In a thread the user opened beside one workflow to build it, these tools work on that workflow only: read_workflow without an id reads it and lists the bots on this computer, and its agent() calls may name any of those bots. Keep the script one the canvas can draw: the shape read_workflow gives, one `// @node` line and one `await agent(text, { bot: botId, required: true, label })` per step, a step's task at the start of its text (\"Task\\n\\n\" + step1); save_workflow refuses any other. Save once the user has said what to change.";

pub fn tools() -> Value {
    json!([
        {"name":"list_workflows","description":"List local workflows available to run. Only your own entries include run history.","inputSchema":{"type":"object","properties":{}}},
        {"name":"read_workflow","description":"Read one of this bot's workflows, including its script and revision.","inputSchema":{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}},
        {"name":"save_workflow","description":"Replace one of this bot's scripts. Send baseRevision from read_workflow. Omit id to create one.","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"baseRevision":{"type":"integer"},"script":{"type":"string"},"title":{"type":"string"},"triggers":{"type":"array","items":{"type":"object"},"description":"The workflow's triggers, each {\"id\":\"t1\",\"kind\":\"trigger\",\"at\":{\"x\":80,\"y\":80},\"fields\":{\"trigger\":\"manual\"}} (\"webhook\" in the place of \"manual\"). A schedule has a time as well, in the user's IANA zone: \"fields\":{\"trigger\":\"schedule\",\"timezone\":\"Europe/Rome\"},\"schedule\":{\"type\":\"cron\",\"expression\":\"0 9 * * *\",\"timeZone\":\"Europe/Rome\"}. Left out, they stay as they are, and a new workflow only starts by hand"}},"required":["script"]}},
        {"name":"run_workflow","description":"Start an owned or listed runOnly workflow. A graph waits for its previous run to end. Script runs are independent.","inputSchema":{"type":"object","properties":{"id":{"type":"string"},"input":{"type":"string"},"budget":{"type":"integer","minimum":1,"maximum":super::budget::MAX_TOKENS,"description":"Optional token limit for script execution only. Canvas workflows do not accept a limit. Counts reported usage after each step."},"args":{"description":"JSON value for script args. When present, takes precedence over input."}},"required":["id"]}}
    ])
}

/// Read the caller's current mode and workflow binding together on each call.
pub async fn call(workflows: &Workflows, hub: &Arc<Hub>, bot: &str, name: &str, args: &Value) -> Result<Value> {
    let caller =
        hub.store.bot(bot)?.filter(|row| !row.deleted && !row.config.is_group()).context("unknown bot")?.config;
    match &caller.workflow {
        Some(workflow) => bound(workflows, hub, bot, workflow, name, args).await,
        None => owned(workflows, hub, &caller, name, args).await,
    }
}

/// The tools of a thread building `workflow`: that workflow only, whoever owns it, its steps on any bot here.
async fn bound(
    workflows: &Workflows,
    hub: &Arc<Hub>,
    thread: &str,
    workflow: &str,
    name: &str,
    args: &Value,
) -> Result<Value> {
    if let Some(id) = args["id"].as_str().filter(|id| !id.is_empty() && *id != workflow) {
        bail!("this thread builds one workflow ({workflow}), not {id}");
    }
    match name {
        "list_workflows" => Ok(json!({"workflows": [workflows.workflow(hub, workflow, false)?["workflow"].clone()]})),
        "read_workflow" => {
            let mut read = workflows.workflow(hub, workflow, false)?;
            read["bots"] = Value::Array(step_bots(hub)?);
            Ok(read)
        }
        "save_workflow" => {
            let script = args["script"].as_str().context("`script` is required")?;
            if !super::script::draws(crate::workflows::executor::known_harness, script)? {
                bail!(
                    "the canvas can't draw this script, so the user couldn't edit it there: keep the shape read_workflow \
                     gave, one `// @node` line and one `await agent(text, {{ bot: botId, required: true, label }})` per step, with a step's \
                     task at the start of its text (`\"Task\\n\\n\" + step1`), not in the options"
                );
            }
            let names = named_bots(hub, script)?;
            let base = args["baseRevision"].as_i64().context("`baseRevision` is required")?;
            // Everything is checked before the card: the user is never asked for a save that then fails.
            let triggers = asked_triggers(hub, args)?;
            let steps = if names.is_empty() {
                "Its steps message no bot.".to_owned()
            } else {
                format!("Its steps message {}.", names.join(", "))
            };
            confirm(
                hub,
                thread,
                Gate::Always,
                Kind::SaveWorkflow,
                json!({"workflow": workflow, "base": base, "script": script, "triggers": args["triggers"]}),
                save_title(args),
                script_detail(REPLACES, &steps, triggers, script),
            )
            .await
        }
        "run_workflow" => {
            confirm(
                hub,
                thread,
                Gate::Always,
                Kind::RunWorkflow,
                run_payload(hub, thread, workflow, args)?,
                "Run workflow".to_owned(),
                RUN_DETAIL.to_owned(),
            )
            .await
        }
        _ => bail!("unknown workflow tool"),
    }
}

/// The bots a step may name: this computer's, not its threads, groups or the box of threads without a bot.
fn step_bots(hub: &Hub) -> Result<Vec<Value>> {
    Ok(hub
        .store
        .bots()?
        .into_iter()
        .filter(|row| !row.deleted && !row.config.plain && !row.config.is_group())
        .map(|row| json!({"id": row.config.id, "name": row.config.name}))
        .collect())
}

/// The names of the bots `script`'s steps message, each checked to be one a step may name.
fn named_bots(hub: &Hub, script: &str) -> Result<Vec<String>> {
    let bots = step_bots(hub)?;
    let mut names = Vec::new();
    for id in super::script::agent_ids(crate::workflows::executor::known_harness, script)? {
        let Some(bot) = bots.iter().find(|bot| bot["id"] == id.as_str()) else {
            bail!("agent() names {id}, which isn't a bot on this computer: read_workflow lists them");
        };
        let name = bot["name"].as_str().unwrap_or(&id).to_owned();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

async fn owned(workflows: &Workflows, hub: &Arc<Hub>, caller: &BotConfig, name: &str, args: &Value) -> Result<Value> {
    let bot = caller.id.as_str();
    let gate = Gate::Own(OwnAction::Workflow, caller);
    match name {
        "list_workflows" => {
            let rows = store::list_owned(&hub.store, bot)?;
            let mut workflows: Vec<_> = rows.into_iter().filter(|row| !row.is_null()).collect();
            if local_caller(hub, caller) {
                workflows.extend(store::run_only(&hub.store, bot)?);
            }
            Ok(json!({"workflows": workflows}))
        }
        "read_workflow" => {
            let id = required(args, "id")?;
            require_owner(hub, bot, id)?;
            workflows.workflow(hub, id, false)
        }
        "save_workflow" => {
            let script = args["script"].as_str().context("`script` is required")?;
            own_agents(script, bot)?;
            let title = args["title"].as_str().unwrap_or("Workflow");
            if let Some(id) = args["id"].as_str() {
                require_owner(hub, bot, id)?;
                let base = args["baseRevision"].as_i64().context("`baseRevision` is required")?;
                let triggers = asked_triggers(hub, args)?;
                confirm(
                    hub,
                    bot,
                    gate,
                    Kind::SaveWorkflow,
                    json!({"workflow": id, "base": base, "script": script, "triggers": args["triggers"]}),
                    save_title(args),
                    script_detail(REPLACES, "It stays this bot's.", triggers, script),
                )
                .await
            } else {
                let triggers = asked_triggers(hub, args)?.unwrap_or_else(|| triggers_line(&default_graph()));
                confirm(
                    hub,
                    bot,
                    gate,
                    Kind::CreateWorkflow,
                    json!({"title": title, "script": script, "triggers": args["triggers"], "owner": bot}),
                    save_title(args),
                    script_detail("Creates this workflow.", "It starts enabled.", Some(triggers), script),
                )
                .await
            }
        }
        "run_workflow" => {
            let id = required(args, "id")?;
            let shared = store::owner(&hub.store, id)?.as_deref() != Some(bot);
            let result = request_run(hub, caller, id, args, shared).await;
            if shared {
                let outcome = if result.is_ok() { "started" } else { "refused" };
                let mut props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
                if let Err(error) = &result {
                    props.insert("error".to_owned(), crate::analytics::category(error).into());
                }
                crate::analytics::capture(hub, crate::analytics::Event::WorkflowSharedRun, props);
            }
            result
        }
        _ => bail!("unknown workflow tool"),
    }
}

fn local_caller(hub: &Hub, caller: &BotConfig) -> bool {
    if caller.is_thread() {
        crate::chat::work::local_workflow_task(&hub.store, caller).is_some()
    } else {
        !caller.is_group() && !crate::store::is_side_id(&caller.id)
    }
}

async fn request_run(hub: &Arc<Hub>, caller: &BotConfig, id: &str, args: &Value, shared: bool) -> Result<Value> {
    let bot = &caller.id;
    if shared && !local_caller(hub, caller) {
        bail!("workflow unavailable to this caller");
    }
    let mut payload = run_payload(hub, bot, id, args)?;
    if shared {
        payload["runOnly"] = true.into();
        if caller.is_thread() {
            payload["taskId"] =
                crate::chat::work::local_workflow_task(&hub.store, caller).context("task ended")?.into();
        }
    }
    let title = format!("Run workflow: {}", payload["title"].as_str().unwrap_or(id));
    confirm(hub, bot, Gate::Own(OwnAction::Workflow, caller), Kind::RunWorkflow, payload, title, RUN_DETAIL.to_owned())
        .await
}

fn require_owner(hub: &Hub, bot: &str, id: &str) -> Result<()> {
    if store::owner(&hub.store, id)?.as_deref() != Some(bot) {
        bail!("only a workflow's creator can read or change its script through these tools");
    }
    Ok(())
}

fn own_agents(script: &str, bot: &str) -> Result<()> {
    if super::script::agent_ids(crate::workflows::executor::known_harness, script)?.iter().any(|id| id != bot) {
        bail!("Name your own bot in agent()");
    }
    Ok(())
}

const RUN_DETAIL: &str = "It can message the bots in its steps, including their tools and computer use.";
const REPLACES: &str = "Replaces this workflow's script.";

/// The title of a save's card, with the name the bot gave the workflow.
fn save_title(args: &Value) -> String {
    match args["title"].as_str() {
        Some(title) => format!("Save workflow: {title}"),
        None => "Save workflow".to_owned(),
    }
}

/// What a card says of a save, each line a phrase of the apps': what it does, what holds after it, what starts the
/// workflow when that is set, and last the script as written.
fn script_detail(does: &str, then: &str, triggers: Option<String>, script: &str) -> String {
    let script = format!("Script ({} characters):\n{}", script.chars().count(), clip(script));
    [Some(does.to_owned()), Some(then.to_owned()), triggers, Some(script)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
}

/// A run's payload, its request key made before the card: a run started again with it is the same run.
fn run_payload(hub: &Hub, home: &str, workflow: &str, args: &Value) -> Result<Value> {
    let (summary, _) = store::load(&hub.store, workflow)?.context("workflow not found")?;
    let mut payload = json!({"workflow": workflow, "request": Uuid::new_v4().to_string(), "input": args["input"].as_str().unwrap_or("")});
    if let Some(value) = args.get("args") {
        payload["args"] = value.clone();
    }
    if let Some(total) = super::budget::limit(args)? {
        if summary["source"] != "script" {
            bail!("Only script runs accept a token budget");
        }
        payload["budget"] = total.into();
    }
    payload["home"] = home.into();
    payload["title"] = summary["title"].clone();
    payload["revision"] = summary["revision"].clone();
    payload["file"] = super::worker::file(&hub.store, workflow)?.into();
    Ok(payload)
}

/// The canvas chat always asks. Ordinary chats use their current approval mode.
async fn confirm(
    hub: &Arc<Hub>,
    bot: &str,
    gate: Gate<'_>,
    kind: Kind,
    payload: Value,
    title: String,
    detail: String,
) -> Result<Value> {
    let ask = Ask { kind, payload, title, detail: clip(&detail), gate, deadline: crate::actions::deadline() };
    crate::actions::ask(hub, bot, ask).await
}

/// A workflow's save, creation or run the user allowed, from its payload. A save whose workflow changed since its
/// card is refused by its revision.
pub(crate) fn execute(hub: &Hub, kind: Kind, payload: &Value) -> Result<Value> {
    let text = |key: &str| payload[key].as_str().with_context(|| format!("this workflow change has no {key}"));
    let workflows = &hub.workflows;
    match kind {
        Kind::SaveWorkflow => {
            let base = payload["base"].as_i64().context("this save has no revision")?;
            let triggers = triggers_of(payload)?;
            workflows.save_script(hub, text("workflow")?, base, Some(text("script")?), triggers.as_ref())
        }
        Kind::CreateWorkflow => {
            let owner = text("owner")?;
            workflows.create(hub, text("title")?, None, Some(text("script")?), triggers_of(payload)?, Some(owner))
        }
        Kind::RunWorkflow => {
            if let Some(task) = payload.get("taskId") {
                let home = hub.store.bot(text("home")?)?.filter(|row| !row.deleted).context("missing caller")?;
                if crate::chat::work::local_workflow_task(&hub.store, &home.config).as_deref() != task.as_str() {
                    bail!("task changed before approval");
                }
            }
            let detail = super::service::start_with(
                hub,
                text("workflow")?,
                text("request")?,
                None,
                super::run::Input::Chat(payload),
            )?;
            if payload["runOnly"] == true {
                // A run-only caller receives its receipt, never the graph or the other steps' inputs.
                let run = &detail["run"];
                return Ok(json!({"run":{"id":run["id"],"workflowId":run["workflowId"],"status":run["status"],
                    "revision":payload["revision"]}}));
            }
            Ok(detail)
        }
        _ => bail!("not a workflow's action"),
    }
}

fn clip(text: &str) -> String {
    let mut count = 0usize;
    let mut end = text.len();
    for (index, ch) in text.char_indices() {
        let next = count + ch.len_utf16();
        if next > MAX_CARD_DETAIL.saturating_sub(1) {
            end = index;
            break;
        }
        count = next;
    }
    if end == text.len() { text.to_owned() } else { format!("{}…", &text[..end]) }
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().filter(|s| !s.is_empty()).with_context(|| format!("`{key}` is required"))
}

/// What the card says of the triggers of a save the user isn't asked for yet. Refusing them counts as refusing the save
/// does.
fn asked_triggers(hub: &Hub, args: &Value) -> Result<Option<String>> {
    let given = triggers_of(args).inspect_err(|error| count_refusal(hub, args["script"].as_str(), error))?;
    Ok(given.as_ref().map(triggers_line))
}

/// The triggers a save gives the workflow, checked as the save checks them.
fn triggers_of(args: &Value) -> Result<Option<Graph>> {
    if args.get("triggers").is_none() || args["triggers"].is_null() {
        return Ok(None);
    }
    let mut nodes: Vec<Node> = serde_json::from_value(args["triggers"].clone()).context("`triggers` is invalid")?;
    nodes.retain(|node| node.kind == NodeKind::Trigger);
    let given = Graph { nodes, edges: Vec::new(), strokes: Vec::new() };
    graph::validate(&given, &|_| BotState::Ok)?;
    Ok((!given.nodes.is_empty()).then_some(given))
}

/// Only the validated trigger descriptions belong in chat. The card detail also contains the script.
pub(crate) fn approval_notice(title: &str, payload: &Value) -> Result<String> {
    let mut text = format!("Approved\n{title}");
    if let Some(given) = triggers_of(payload)? {
        text.push('\n');
        text.push_str(&triggers_line(&given));
    }
    Ok(text)
}

/// What starts the workflow, a line of its card for each: the apps translate a line whole.
fn triggers_line(given: &Graph) -> String {
    let words = |node: &Node| match &node.schedule {
        Some(schedule) => schedule.description(),
        None if field_str(&node.fields, "trigger") == Some(TriggerKind::Webhook.as_str()) => "Webhook".to_owned(),
        None => "Manual".to_owned(),
    };
    given.nodes.iter().map(|node| format!("Triggers: {}", words(node))).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::bot::Cmd;
    use crate::remote::identity::Identity;
    use crate::store::{BotConfig, Store};
    use crate::workflows::script::fixtures::body;
    use std::time::Duration;

    fn hub() -> Arc<Hub> {
        let dir = std::env::temp_dir().join(format!("codync-wf-tools-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a temp dir");
        let store = Store::open(&dir.join("t.db")).expect("a store");
        Hub::new(store, "host".into(), Identity::load_or_create(&dir).expect("an identity"), "t".into(), 0)
    }

    fn bot(hub: &Hub, cfg: Value) {
        let cfg: BotConfig = serde_json::from_value(cfg).expect("a bot config");
        hub.store.save_bot(&cfg).expect("saved");
    }

    #[tokio::test]
    async fn an_unrestricted_owner_saves_and_runs_with_notices_but_no_cards() {
        let hub = hub();
        bot(&hub, json!({"id":"dev","name":"Dev","backend":"codex","cwd":"/nowhere","mode":"agent-full-access"}));
        let script = "export const meta = {name:'News'}\nreturn args.input;";
        let save = json!({"title":"News","script":script});
        let made = call(&hub.workflows, &hub, "dev", "save_workflow", &save).await.unwrap();
        let id = &made["workflow"]["id"];
        let edit = json!({"id":id,"baseRevision":1,"script":format!("{script}\n// edit")});
        assert_eq!(call(&hub.workflows, &hub, "dev", "save_workflow", &edit).await.unwrap()["ok"], true);
        let stale = json!({"id":id,"baseRevision":1,"script":script});
        assert_eq!(call(&hub.workflows, &hub, "dev", "save_workflow", &stale).await.unwrap()["conflict"], true);
        let run = json!({"id":id,"input":"private"});
        assert!(call(&hub.workflows, &hub, "dev", "run_workflow", &run).await.unwrap()["run"]["id"].is_string());
        let entries = hub.store.entries_since(0, 100).unwrap();
        let notices: Vec<_> = entries
            .iter()
            .filter(|e| e.kind == "notice" && e.bot_id == "dev")
            .map(|e| e.data["text"].as_str().unwrap())
            .collect();
        assert_eq!(
            notices,
            ["Approved\nSave workflow: News", "Approved\nSave workflow", "Approved\nRun workflow: News"]
        );
        bot(&hub, json!({"id":"other","name":"Other","backend":"claude","cwd":"/nowhere","mode":"bypassPermissions"}));
        let receipt = call(&hub.workflows, &hub, "other", "run_workflow", &run).await.unwrap();
        assert!(receipt["run"]["id"].is_string());
        assert!(receipt["run"].get("graph").is_none());
    }

    #[tokio::test]
    async fn a_ceiling_or_a_change_to_auto_keeps_the_owners_card() {
        let hub = hub();
        for (mode, access) in
            [("bypassPermissions", codync_network::Access::Ask), ("auto", codync_network::Access::Allow)]
        {
            bot(&hub, json!({"id":"dev","name":"Dev","backend":"claude","cwd":"/nowhere","mode":mode}));
            hub.ceilings.set("dev", access);
            let (_, payload) = asked(&hub, "dev", json!({"script":news()})).await;
            assert_eq!(payload["owner"], "dev");
        }
    }

    #[tokio::test]
    async fn a_chat_launch_is_bound_to_its_revision_and_returns_once_to_its_caller() {
        let hub = hub();
        bot(&hub, json!({"id":"dev","name":"Dev","backend":"claude","cwd":"/nowhere"}));
        let script = r#"export const meta = {name:"News"}
return args.input;"#;
        let made = hub.workflows.create(&hub, "News", None, Some(script), None, Some("dev")).unwrap();
        let id = made["workflow"]["id"].as_str().unwrap();
        let card =
            run_payload(&hub, "dev", id, &json!({"home":"other","args":{"answer":42,"secret":"hidden"}})).unwrap();
        assert!(run_payload(&hub, "dev", id, &json!({"budget":100})).unwrap_err().to_string().contains("Only script"));
        let mut stale = card.clone();
        stale["revision"] = 0.into();
        assert!(execute(&hub, Kind::RunWorkflow, &stale).is_err());
        let started = execute(&hub, Kind::RunWorkflow, &card).unwrap();
        let run = &started["run"]["id"];
        let record = format!("workflow-{}", run.as_str().unwrap());
        for _ in 0..2 {
            assert_eq!(execute(&hub, Kind::RunWorkflow, &card).unwrap()["run"]["id"], *run);
            crate::workflows::results::deliver(&hub).unwrap();
        }
        let read = hub.store.record("dev", &record).unwrap().unwrap();
        assert_eq!(read.news.len(), 1);
        let result: Value = serde_json::from_str(&read.news[0].text).unwrap();
        assert_eq!(result["runId"], *run);
        assert_eq!(result["status"], started["run"]["status"]);
        assert!(!read.news[0].text.contains("hidden"));
        assert!(hub.store.record("other", &record).unwrap().is_none());
    }

    #[tokio::test]
    async fn an_inactive_thread_cannot_claim_local_access_by_naming_a_bot_or_task() {
        let hub = hub();
        bot(&hub, json!({"id":"dev","name":"Dev","backend":"claude","cwd":"/nowhere"}));
        bot(
            &hub,
            json!({"id":"thread-1","threadOf":"dev","name":"Idle","backend":"claude","cwd":"/nowhere",
                         "mode":"bypassPermissions"}),
        );
        let made = hub.workflows.create(&hub, "Local", None, None, None, None).unwrap();
        let args = json!({"id":made["workflow"]["id"],"taskId":"other","home":"dev","runOnly":false});
        let list = call(&hub.workflows, &hub, "thread-1", "list_workflows", &args).await.unwrap();
        assert_eq!(list["workflows"], json!([]));
        let failure = call(&hub.workflows, &hub, "thread-1", "run_workflow", &args).await.unwrap_err();
        assert!(failure.to_string().contains("unavailable"));
    }

    #[tokio::test]
    async fn a_thread_building_a_workflow_reaches_that_one_only() {
        let hub = hub();
        bot(&hub, json!({"id": "dev", "name": "Dev", "backend": "claude", "cwd": "/nowhere"}));
        let made = hub.workflows.create(&hub, "Mine", None, None, None, None).expect("created");
        let id = made["workflow"]["id"].as_str().expect("an id").to_owned();
        let other = hub.workflows.create(&hub, "Other", None, None, None, None).expect("created");
        let other = other["workflow"]["id"].as_str().expect("an id").to_owned();
        bot(
            &hub,
            json!({"id": "thread-1", "name": "t", "backend": "claude", "cwd": "/nowhere", "threadOf": "dev", "workflow": id}),
        );

        let read = call(&hub.workflows, &hub, "thread-1", "read_workflow", &json!({})).await.expect("read");
        assert_eq!(read["workflow"]["id"], id.as_str());
        assert_eq!(read["bots"], json!([{"id": "dev", "name": "Dev"}]));
        let listed = call(&hub.workflows, &hub, "thread-1", "list_workflows", &json!({})).await.expect("listed");
        assert_eq!(listed["workflows"].as_array().map(Vec::len), Some(1));
        assert!(call(&hub.workflows, &hub, "thread-1", "read_workflow", &json!({"id": other})).await.is_err());
        // A regular bot sees both human-created workflows as run-only.
        let own = call(&hub.workflows, &hub, "dev", "list_workflows", &json!({})).await.expect("listed");
        let rows = own["workflows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|w| w["runOnly"] == true && w.get("script").is_none()));
    }

    /// What the card of a save `caller` asks for says, and what allowing it does.
    async fn asked(hub: &Arc<Hub>, caller: &str, args: Value) -> (String, Value) {
        let mut actor = hub.attach_bot_for_test(caller);
        let (host, bot) = (hub.clone(), caller.to_owned());
        let saving = tokio::spawn(async move { call(&host.workflows, &host, &bot, "save_workflow", &args).await });
        loop {
            let cmd = tokio::time::timeout(Duration::from_secs(10), actor.recv()).await.expect("a card").expect("open");
            if let Cmd::ShowAction { detail, action, .. } = cmd {
                let row = hub.store.action(&action).expect("read").expect("a row");
                saving.abort();
                return (detail, row.payload);
            }
        }
    }

    /// Asks `dev` for the news and shows the answer.
    fn news() -> String {
        body(
            r#"const a = await agent("What is new?", { bot: "dev", required: true }); await output({ target: "notify", text: a });"#,
        )
    }

    fn trigger(id: &str, fields: &Value) -> Value {
        json!({"id": id, "kind": "trigger", "at": {"x": 80, "y": 80}, "fields": fields})
    }

    fn daily() -> Value {
        let mut daily = trigger("t1", &json!({"trigger": "schedule", "timezone": "UTC"}));
        daily["schedule"] = json!({"type": "cron", "expression": "0 9 * * *", "timeZone": "UTC"});
        daily
    }

    #[tokio::test]
    async fn a_new_workflow_starts_the_way_the_bot_gave_and_its_card_says() {
        let hub = hub();
        bot(&hub, json!({"id": "dev", "name": "Dev", "backend": "claude", "cwd": "/nowhere"}));
        let hook = trigger("t2", &json!({"trigger": "webhook"}));
        for (triggers, kinds, said) in [
            (
                json!([daily(), hook]),
                vec!["schedule", "webhook"],
                "Triggers: Every day at 09:00 · UTC\nTriggers: Webhook\n",
            ),
            (Value::Null, vec!["manual"], "Triggers: Manual\n"),
        ] {
            let args = json!({"title": "News", "script": news(), "triggers": triggers});
            let (detail, payload) = asked(&hub, "dev", args).await;
            let made = execute(&hub, Kind::CreateWorkflow, &payload).expect("created");
            let nodes = made["workflow"]["graph"]["nodes"].as_array().expect("nodes");
            let started: Vec<_> = nodes.iter().filter_map(|node| node["fields"]["trigger"].as_str()).collect();
            assert_eq!(started, kinds);
            assert!(detail.contains(said), "{detail}");
        }
    }

    #[tokio::test]
    async fn automatic_saves_show_only_the_supplied_triggers_in_chat() {
        let hub = hub();
        bot(&hub, json!({"id":"dev","name":"Dev","backend":"codex","cwd":"/nowhere","mode":"agent-full-access"}));
        let script = format!("{}\n// Triggers: private script", news());
        let save = json!({"title":"News","script":script,"triggers":[daily()]});
        let made = call(&hub.workflows, &hub, "dev", "save_workflow", &save).await.unwrap();
        let hook = trigger("private-id", &json!({"trigger":"webhook"}));
        let edit = json!({"id":made["workflow"]["id"],"baseRevision":1,"script":script,"triggers":[hook]});
        let saved = call(&hub.workflows, &hub, "dev", "save_workflow", &edit).await.unwrap();
        assert_eq!(saved["ok"], true);
        let entries = hub.store.entries_since(0, 100).unwrap();
        let notices: Vec<_> = entries.iter().filter(|e| e.kind == "notice").map(|e| &e.data["text"]).collect();
        assert_eq!(
            notices,
            [
                "Approved\nSave workflow: News\nTriggers: Every day at 09:00 · UTC",
                "Approved\nSave workflow\nTriggers: Webhook",
            ]
        );
    }

    #[tokio::test]
    async fn a_save_that_gives_triggers_says_them_on_its_card() {
        let hub = hub();
        bot(&hub, json!({"id": "dev", "name": "Dev", "backend": "claude", "cwd": "/nowhere"}));
        let made = hub.workflows.create(&hub, "News", None, Some(&news()), None, Some("dev")).expect("created");
        let id = &made["workflow"]["id"];
        let thread = json!({"id": "thread-1", "name": "t", "backend": "claude", "cwd": "/nowhere", "threadOf": "dev",
            "workflow": id, "mode":"bypassPermissions"});
        bot(&hub, thread);
        for caller in ["dev", "thread-1"] {
            let mut args = json!({"id": id, "baseRevision": 1, "script": news()});
            let (detail, _) = asked(&hub, caller, args.clone()).await;
            assert!(!detail.contains("Triggers:"), "{detail}");
            args["triggers"] = json!([daily()]);
            let (detail, _) = asked(&hub, caller, args).await;
            assert!(detail.contains("Triggers: Every day at 09:00 · UTC\n"), "{detail}");
        }
    }

    #[tokio::test]
    async fn a_schedule_without_its_time_is_refused_before_the_user_is_asked() {
        let hub = hub();
        bot(&hub, json!({"id": "dev", "name": "Dev", "backend": "claude", "cwd": "/nowhere"}));
        let unset = trigger("t1", &json!({"trigger": "schedule", "timezone": "UTC"}));
        let args = json!({"title": "secret", "script": news(), "triggers": [unset]});
        let _actor = hub.attach_bot_for_test("dev");
        let refused = call(&hub.workflows, &hub, "dev", "save_workflow", &args).await.expect_err("refused").to_string();
        assert_eq!(refused, "Pick when this workflow runs");
        assert_eq!(crate::actions::pending_of(&hub, "dev").len(), 0);
        let sent = crate::analytics::tests::drained(&hub);
        let failed: Vec<_> = sent.iter().filter(|event| event["event"] == "workflow_script_save_failed").collect();
        assert_eq!(failed.iter().map(|event| &event["properties"]["problem"]).collect::<Vec<_>>(), ["schedule"]);
        assert!(!format!("{failed:?}").contains("secret"), "{failed:?}");
    }

    #[test]
    fn a_step_names_a_bot_on_this_computer() {
        let hub = hub();
        bot(&hub, json!({"id": "dev", "name": "Dev", "backend": "claude", "cwd": "/nowhere"}));
        let script = |bot: &str| {
            let graph: Graph = serde_json::from_value(json!({
                "nodes": [
                    {"id": "t1", "kind": "trigger", "at": {"x": 0, "y": 0}, "fields": {"trigger": "manual"}},
                    {"id": "a1", "kind": "agent", "at": {"x": 400, "y": 0}, "fields": {"botId": bot, "task": "Hi"}}
                ],
                "edges": [{"id": "t1-a1", "from": "t1", "to": "a1", "type": "text"}]
            }))
            .expect("a graph");
            super::super::script::generate("T", &graph)
        };
        assert_eq!(named_bots(&hub, &script("dev")).expect("named"), vec!["Dev".to_owned()]);
        assert!(named_bots(&hub, &script("nobody")).is_err());
        assert!(super::super::script::draws(crate::workflows::executor::known_harness, &script("dev")).expect("read"));
        // A task in the options instead of the text leaves the canvas nothing to draw.
        let decided = "export const meta = {\n  name: \"T\",\n  description: \"\"\n}\n\n  // @node a1\n  const step1 = await agent(args.input, { bot: \"dev\", required: true, label: \"Agent\", task: \"Hi\" })\n  return step1\n";
        assert!(super::super::script::draws(crate::workflows::executor::known_harness, decided).is_err());
    }
}
