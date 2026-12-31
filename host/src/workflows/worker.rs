//! A local starter grants one script the use of a configured agent. A run
//! pins the choice, not a second copy of its credentials or executable.
use super::composition;
use super::executor::{self, Harness, Names, Request};
use super::script_child::WorkerFresh;
use crate::hub::Hub;
use crate::store::{BotConfig, Store, now_ms};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

pub(super) fn actor(step: &str) -> String {
    format!("thread-workflow-{step}")
}

pub(crate) fn private(id: &str) -> bool {
    id.starts_with("thread-workflow-")
}

pub(super) fn declared(requests: &[Request], call: &WorkerFresh) -> bool {
    if let Some(worker) = &call.worker {
        return call.bot.is_empty()
            && worker.bot.is_none()
            && worker.label.as_deref().unwrap_or_default() == call.label
            && requests.iter().any(|r| {
                r.bot.is_none()
                    && r.label.as_ref().is_none_or(|label| label == &call.label)
                    && r.agent_type == worker.agent_type
                    && r.disallowed_tools == worker.disallowed_tools
                    && r.isolation == worker.isolation
                    && r.model == worker.model
                    && r.harness == worker.harness
                    && r.effort == worker.effort
            });
    }
    !private(&call.bot) && requests.iter().any(|r| r.bot.as_ref() == Some(&call.bot))
}

#[derive(Serialize, Deserialize)]
struct Binding {
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    children: String,
    #[serde(default)]
    types: String,
    revision: i64,
    file: String,
    starter: String,
    settings: String,
    #[serde(default)]
    mapping: String,
    overrides: Overrides,
}

impl Binding {
    fn pin_branch(&mut self, store: &Store, id: &str, raw: &str, branch: String) -> Result<()> {
        if let Some(saved) = &self.branch {
            ensure!(*saved == branch, "review the workflow branch again");
        } else {
            self.branch = Some(branch);
            ensure!(
                store.kv_replace(&key(id), raw, &serde_json::to_string(self)?)?,
                "review this workflow's starter again"
            );
        }
        Ok(())
    }
}

fn fingerprint(cfg: &BotConfig) -> Result<String> {
    // Do not treat a rename or reordering the roster as a permission change.
    let value = json!([
        cfg.id,
        cfg.backend,
        cfg.command,
        cfg.login_profile,
        cfg.model,
        cfg.model_options,
        cfg.fallbacks,
        cfg.mode,
        cfg.sandbox,
        cfg.cwd,
        cfg.projects,
        cfg.connectors,
        cfg.computer,
        cfg.browser,
        cfg.shared_folders,
        cfg.self_fallbacks,
        cfg.limits,
        cfg.project_settings,
        cfg.fast_mode
    ]);
    // Keep existing approvals byte-for-byte for starters that still use the agent's servers.
    let value = if cfg.harness_mcp { value } else { json!([value, {"harnessMcp": false}]) };
    Ok(crate::chat::files::digest_hex(&Sha256::digest(serde_json::to_vec(&value)?)))
}

pub(super) fn file(store: &Store, id: &str) -> Result<String> {
    store.with_immediate(|tx| {
        let location = super::definitions::location::describe(tx, id)?;
        Ok(location["file"].as_str().context("missing workflow file")?.to_owned())
    })
}

pub(super) fn key(id: &str) -> String {
    format!("workflow.starter.{id}")
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Overrides {
    workflow: Option<Harness>,
    steps: std::collections::BTreeMap<String, Harness>,
}

impl Overrides {
    pub(super) fn checked(value: Option<&Value>, requests: &[Request]) -> Result<Self> {
        let picks: Self = value.map(|v| serde_json::from_value(v.clone())).transpose()?.unwrap_or_default();
        for key in picks.steps.keys() {
            ensure!(
                !key.trim().is_empty()
                    && key.chars().count() <= 80
                    && requests
                        .iter()
                        .filter(|r| r.bot.is_none() && !r.repeated_label_in_call && r.label.as_ref() == Some(key))
                        .count()
                        == 1
                    && requests.iter().filter(|r| r.bot.is_none()).all(|r| r.label.is_some()),
                "review step labels before applying an override"
            );
        }
        for request in requests {
            picks.apply(request).0.check()?;
        }
        Ok(picks)
    }

    pub(super) fn apply(&self, request: &Request) -> (Request, Option<&'static str>) {
        let step = request.label.as_ref().and_then(|key| self.steps.get(key));
        if request.bot.is_none()
            && let Some(harness) = step.or(self.workflow.as_ref())
        {
            return (
                Request {
                    isolation: request.isolation.clone(),
                    agent_type: request.agent_type.clone(),
                    disallowed_tools: request.disallowed_tools.clone(),
                    harness: Some(harness.clone()),
                    label: request.label.clone(),
                    ..Request::default()
                },
                Some(if step.is_some() { "step" } else { "workflow" }),
            );
        }
        (request.clone(), None)
    }
}

/// The script editor can only run named agents without a local starter picker.
pub(crate) fn check_editor_script(script: &str) -> Result<()> {
    ensure!(super::script::requests(script)?.iter().all(|r| r.bot.is_some()), "Name your own bot in agent()");
    Ok(())
}

pub(crate) fn bind(hub: &Hub, id: &str, revision: i64, bot: &str, picks: Option<&Value>) -> Result<Value> {
    let _gate = hub.workflows.enter();
    let (summary, _) = super::store::load(&hub.store, id)?.context("This workflow was deleted")?;
    ensure!(summary["revision"] == revision, "This workflow was edited somewhere else");
    let (plan, _) = prepare_plan(hub, id, &summary, bot, picks)?;
    hub.store.kv_set_stamped(&key(id), |_| Ok(serde_json::to_string(&plan.binding)?))?;
    hub.emit_workflow(json!({"type":"workflow","change":"settings","workflowId":id}));
    Ok(json!({"starter":bot,"revision":revision}))
}

fn json_digest(value: &impl Serialize) -> Result<String> {
    Ok(crate::chat::files::digest_hex(&Sha256::digest(serde_json::to_vec(value)?)))
}

// Snapshot the pre-upgrade mapping before any caller can change it. Never refresh an existing digest.
pub(super) fn migrate_bindings(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    let digest = match executor::upgrade_names(tx) {
        Ok(names) => json_digest(&names)?,
        Err(error) => {
            // A repaired table must not silently authorize a different mapping on the next boot.
            tracing::warn!(error = format!("{error:#}"), "workflow model names need review");
            "invalid".to_owned()
        }
    };
    tx.execute(
        "UPDATE kv SET v=json_insert(v,'$.mapping',?1)
         WHERE k GLOB 'workflow.starter.*'
         AND CASE WHEN json_valid(v) THEN json_type(v,'$.mapping') IS NULL ELSE 0 END",
        [digest],
    )?;
    Ok(())
}

fn prepare_plan(hub: &Hub, id: &str, summary: &Value, bot: &str, picks: Option<&Value>) -> Result<(Plan, BotConfig)> {
    ensure!(summary["fileProblem"].is_null(), "This workflow was edited somewhere else");
    let revision = summary["revision"].as_i64().context("missing workflow revision")?;
    let owner = super::store::owner(&hub.store, id)?;
    ensure!(owner.as_deref().is_none_or(|s| s == bot), "Name your own bot in agent()");
    let cfg = executor::starter(&hub.store, bot)?;
    let src = summary["script"].as_str().context("missing script")?;
    let file = file(&hub.store, id)?;
    let children = composition::resolve(&hub.store, id, &cfg, &file, src)?;
    let requests = composition::requests(src, &children)?;
    let overrides = Overrides::checked(picks, &requests)?;
    let types = super::agent_type::read(&cfg, &file, &requests)?;
    let names = executor::names(&hub.store)?;
    let binding = Binding {
        mapping: json_digest(&names)?,
        branch: Some(composition::branch(&file)?),
        children: composition::fingerprint(&children)?,
        types: super::agent_type::digest(&types)?,
        overrides,
        revision,
        file,
        starter: bot.to_owned(),
        settings: fingerprint(&cfg)?,
    };
    Ok((Plan { children, types, binding, names }, cfg))
}

#[derive(Serialize, Deserialize)]
struct Plan {
    #[serde(default)]
    children: composition::Children,
    #[serde(default)]
    types: super::agent_type::Types,
    binding: Binding,
    names: Names,
}

pub(super) fn preflight(hub: &Hub, id: &str, summary: &Value) -> Result<Option<String>> {
    let src = summary["script"].as_str().context("missing script")?;
    if super::script::children(src)?.is_empty() && super::script::requests(src)?.iter().all(|r| r.bot.is_some()) {
        return Ok(None);
    }
    let store = &hub.store;
    let raw = store.kv_read(&key(id))?.context("choose a workflow starter first")?;
    let mut binding: Binding = serde_json::from_str(&raw)?;
    ensure!(
        summary["revision"] == binding.revision && file(store, id)? == binding.file,
        "review this workflow's starter again"
    );
    let cfg = executor::starter(store, &binding.starter)?;
    ensure!(fingerprint(&cfg)? == binding.settings, "review this workflow's starter again");
    let branch = composition::branch(&binding.file)?;
    let children = composition::resolve(store, id, &cfg, &binding.file, src).and_then(|children| {
        ensure!(binding.children == composition::fingerprint(&children)?, "review changed nested workflows");
        Ok(children)
    });
    if !binding.children.is_empty() {
        let outcome = if children.is_ok() { "ready" } else { "refused" };
        crate::analytics::capture(
            hub,
            crate::analytics::Event::WorkflowComposition,
            serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]),
        );
    }
    let children = children?;
    let requests = composition::requests(src, &children)?;
    let names = executor::names(store)?;
    ensure!(binding.mapping == json_digest(&names)?, "review this workflow's starter again");
    let types = super::agent_type::read(&cfg, &binding.file, &requests)?;
    ensure!(binding.types == super::agent_type::digest(&types)?, "review changed workflow agent definitions");
    for request in requests.iter().filter(|r| r.bot.is_none()) {
        if request.isolation.is_some() {
            let project = project(&cfg, &binding.file)?;
            ensure!(crate::chat::work::in_repo(project), "choose a git project for the workflow starter");
        }
        let chosen = super::agent_type::model(&types, binding.overrides.apply(request).0)?;
        executor::resolve(store, &chosen, Some(&cfg), &names)?;
    }
    binding.pin_branch(store, id, &raw, branch)?;
    Ok(Some(serde_json::to_string(&Plan { children, types, binding, names })?))
}

mod review;
pub(super) use review::authorized;
pub(crate) use review::{preview_run, reviewed_run};

pub(super) fn children(store: &Store, run: &str) -> Result<composition::Children> {
    use rusqlite::OptionalExtension as _;
    let raw: Option<String> = store.with_immediate(|tx| {
        Ok(tx.query_row("SELECT plan FROM workflow_run_workers WHERE run_id=?1", [run], |r| r.get(0)).optional()?)
    })?;
    Ok(match raw {
        Some(raw) => serde_json::from_str::<Plan>(&raw)?.children,
        None => composition::Children::new(),
    })
}

pub(super) fn project<'a>(cfg: &'a BotConfig, file: &str) -> Result<&'a str> {
    let file = std::path::Path::new(file);
    let root = if file.is_absolute() {
        cfg.projects
            .iter()
            .find(|folder| {
                dunce::canonicalize(folder).is_ok_and(|root| {
                    [".codync/workflows", ".claude/workflows"]
                        .iter()
                        .any(|d| file.parent() == Some(root.join(d).as_path()))
                })
            })
            .map(String::as_str)
    } else {
        crate::agent::workspace::default_project(cfg)
    };
    root.context("choose a project for the workflow starter")
}

fn pinned(store: &Store, step: &str) -> Result<(Plan, Request, Option<String>)> {
    let (raw, request, owner) = store.with_immediate(|tx| {
        Ok(tx.query_row(
            "SELECT p.plan,x.request,w.owner_bot_id FROM workflow_steps s
         JOIN workflow_workers x ON x.step_id=s.id JOIN workflow_run_workers p ON p.run_id=s.run_id
         JOIN workflows w ON w.id=s.workflow_id WHERE s.id=?1 AND s.status='running'",
            [step],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)),
        )?)
    })?;
    let plan: Plan = serde_json::from_str(&raw)?;
    let request: Request = serde_json::from_str(&request)?;
    Ok((plan, request, owner))
}

fn checked_starter(store: &Store, step: &str) -> Result<(BotConfig, Plan, Request)> {
    let (plan, request, owner) = pinned(store, step)?;
    let starter = executor::starter(store, &plan.binding.starter)?;
    ensure!(
        owner.as_ref().is_none_or(|id| id == &starter.id)
            && request.bot.is_none()
            && fingerprint(&starter)? == plan.binding.settings,
        "review this workflow's starter again"
    );
    Ok((starter, plan, request))
}

fn config(store: &Store, step: &str) -> Result<(BotConfig, Option<String>)> {
    let (starter, plan, request) = checked_starter(store, step)?;
    let chosen = super::agent_type::model(&plan.types, plan.binding.overrides.apply(&request).0)?;
    let (base, _, _) = executor::resolve(store, &chosen, Some(&starter), &plan.names)?;
    let mut cfg = crate::chat::work::as_side(&starter, base, actor(step), now_ms());
    // interface-text-ok: internal name of the hidden actor, never shown in the roster.
    cfg.name = "Workflow".into();
    cfg.description.clear();
    cfg.plain = true;
    cfg.hidden = true;
    cfg.shared_memory = Some(false);
    cfg.codync_memory = false;
    cfg.harness_memory = false;
    cfg.remember_person = false;
    cfg.agent_messaging = false;
    cfg.manage_team = false;
    cfg.workflow = None;
    cfg.skills.clear();
    cfg.cache_warming = false;
    cfg.idle_compaction = false;
    let source =
        request.isolation.as_ref().map(|_| project(&starter, &plan.binding.file).map(str::to_owned)).transpose()?;
    Ok((cfg, source))
}

pub(crate) fn profile(store: &Store, step: &str, bot: &str) -> Result<Option<super::agent_type::Profile>> {
    if !private(bot) {
        return Ok(None);
    }
    ensure!(actor(step) == bot, "wrong workflow worker");
    let (plan, request, _) = pinned(store, step)?;
    super::agent_type::for_step(&plan.types, request)
}

pub(super) fn source(store: &Store, step: &str) -> Result<String> {
    config(store, step)?.1.context("unexpected workflow worktree")
}

pub(super) fn prepare(hub: &Hub, bot: &str, step: &str) -> Result<()> {
    if !private(bot) {
        return Ok(());
    }
    ensure!(bot == actor(step), "invalid workflow actor");
    let (mut cfg, isolated) = config(&hub.store, step)?;
    if isolated.is_some() {
        cfg.cwd = super::isolation::cwd(&hub.store, step)?;
        cfg.projects.clear();
        cfg.shared_folders.clear();
    }
    if !hub.has_actor(bot) {
        let shared =
            hub.workflows.hub.get().and_then(std::sync::Weak::upgrade).context("workflow service unavailable")?;
        hub.store.save_bot(&cfg)?;
        shared.spawn_bot(cfg);
    }
    Ok(())
}

pub(super) fn begin(hub: &Hub, bot: &str, step: &str) -> Result<bool> {
    if !private(bot) {
        return Ok(false);
    }
    ensure!(bot == actor(step), "invalid workflow actor");
    let (_, isolated) = config(&hub.store, step)?;
    if isolated.is_some() {
        let cwd = super::isolation::cwd(&hub.store, step)?;
        ensure!(hub.store.bot(bot)?.is_some_and(|row| row.config.cwd == cwd), "wrong workflow worktree");
    }
    Ok(true)
}

pub(super) fn reap(hub: &Hub) -> Result<()> {
    let ids = hub.store.with_immediate(|tx| {
        let mut st = tx.prepare(
            "SELECT b.id,s.id FROM bots b LEFT JOIN workflow_steps s
             ON s.id=substr(b.id,length('thread-workflow-')+1) AND s.status='running'
             WHERE b.id GLOB 'thread-workflow-*'",
        )?;
        Ok(st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    for (id, step) in ids {
        if let Some(step) = step {
            match checked_starter(&hub.store, &step) {
                Ok(_) => continue,
                Err(error) => super::run::fail_step(hub, &step, &error.to_string())?,
            }
        }
        hub.stop_actor(&id);
        hub.forget_runtime(&id);
        hub.store.delete_bot(&id)?;
        hub.store.purge_bot(&id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legacy_starter_pins_its_first_branch_without_overwriting_a_newer_choice() {
        let store = Store::open(":memory:".as_ref()).unwrap();
        let raw = r#"{"revision":1,"file":"a.js","starter":"a","settings":"s","overrides":{}}"#;
        store.kv_set(&key("a"), raw).unwrap();
        let legacy = || serde_json::from_str::<Binding>(raw).unwrap();
        legacy().pin_branch(&store, "a", raw, String::new()).unwrap();
        let pinned = store.kv_read(&key("a")).unwrap().unwrap();
        let mut saved: Binding = serde_json::from_str(&pinned).unwrap();
        assert_eq!(saved.branch.as_deref(), Some(""));
        assert!(saved.pin_branch(&store, "a", &pinned, "dev".into()).is_err());
        assert!(legacy().pin_branch(&store, "a", raw, "dev".into()).is_err());
        assert_eq!(store.kv_read(&key("a")).unwrap(), Some(pinned));
    }
    #[test]
    fn linked_workflows_never_fall_back_to_an_unrelated_checkout() {
        let mut bot = crate::chat::calls::context::tests::bot("s", "Starter", "/nowhere");
        let base = dunce::canonicalize(std::env::temp_dir()).unwrap();
        let one = base.parent().unwrap();
        let two = base.join("..").join(base.file_name().unwrap());
        let file = base.join(".codync/workflows/read.js");
        bot.projects = vec![one.to_string_lossy().into_owned()];
        assert!(project(&bot, file.to_str().unwrap()).is_err());
        bot.projects.push(two.to_string_lossy().into_owned());
        assert_eq!(project(&bot, file.to_str().unwrap()).unwrap(), two.to_string_lossy());
        assert_eq!(project(&bot, "workflows/read.js").unwrap(), one.to_string_lossy());
    }

    #[test]
    fn expanding_access_requires_review_but_renaming_does_not() {
        let mut cfg = crate::chat::calls::context::tests::bot("owner", "Starter", "/nowhere");
        let approved = fingerprint(&cfg).unwrap();
        cfg.name = "Renamed".into();
        assert_eq!(fingerprint(&cfg).unwrap(), approved);
        cfg.computer = !cfg.computer;
        assert_ne!(fingerprint(&cfg).unwrap(), approved);
        cfg.computer = !cfg.computer;
        cfg.browser = !cfg.browser;
        assert_ne!(fingerprint(&cfg).unwrap(), approved);
        cfg.browser = !cfg.browser;
        cfg.harness_mcp = false;
        assert_ne!(fingerprint(&cfg).unwrap(), approved);
        cfg.harness_mcp = true;
        assert_eq!(fingerprint(&cfg).unwrap(), approved);
        cfg.shared_folders.insert("extra".into(), vec!["/nowhere".into()]);
        assert_ne!(fingerprint(&cfg).unwrap(), approved);
    }

    #[test]
    fn conditional_models_share_one_step_label_but_separate_calls_do_not() {
        let settings = json!({"steps":{"verify":{"id":"codex"}}});
        let call = r#"await agent("check",{label:"verify", ...(args.fast ? {model:"sonnet"} : {model:"opus"})})"#;
        let script = format!("export const meta={{name:'Test'}}\n{call}");
        let requests = crate::workflows::script::requests(&script).unwrap();
        assert_eq!(requests.len(), 2);
        let picks = Overrides::checked(Some(&settings), &requests).unwrap();
        assert!(requests.iter().all(|r| picks.apply(r).1 == Some("step")));
        let repeated = crate::workflows::script::requests(&format!("{script}\n{call}")).unwrap();
        assert!(Overrides::checked(Some(&settings), &repeated).is_err());
    }

    #[test]
    fn only_a_unique_literal_label_can_select_an_exception() {
        let settings = json!({"steps":{"verify":{"id":"codex"}},"workflow":{"id":"claude"}});
        let verify = Request { label: Some("verify".into()), model: Some("opus".into()), ..Request::default() };
        let other = Request { label: Some("scan".into()), ..Request::default() };
        let picks = Overrides::checked(Some(&settings), &[verify.clone(), other.clone()]).unwrap();
        assert_eq!(picks.apply(&verify).1, Some("step"));
        assert_eq!(picks.apply(&other).1, Some("workflow"));
        assert!(Overrides::checked(Some(&settings), &[verify.clone(), verify.clone()]).is_err());
        assert!(Overrides::checked(Some(&settings), &[verify.clone(), Request::default()]).is_err());
        assert!(Overrides::checked(Some(&settings), &[other]).is_err());
        let bot = Request { bot: Some("original".into()), ..verify };
        assert_eq!(picks.apply(&bot).0, bot);
    }
}
