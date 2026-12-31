//! Portable requests have no login, command or permissions. Those come only from the
//! computer's own choices, after validation against its configured agents.
use crate::agent::fallback::{self, chain};
use crate::hub::Hub;
use crate::store::{BotConfig, Fallback, Store};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MODEL_NAMES: &str = "workflows.modelNames";
const ALIASES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Harness {
    pub id: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Request {
    /// Parser metadata only. Approval still checks each alternative individually.
    #[serde(skip)]
    pub repeated_label_in_call: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disallowed_tools: Vec<String>,
    pub bot: Option<String>,
    pub harness: Option<Harness>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub label: Option<String>,
}

fn word(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 200 && !value.chars().any(char::is_control)
}

impl Harness {
    fn check(&self) -> Result<()> {
        ensure!(
            word(&self.id) && self.model.as_deref().is_none_or(word) && self.effort.as_deref().is_none_or(word),
            "invalid workflow agent setting"
        );
        ensure!(self.id == "custom" || codync_agent::backends::harness(&self.id).is_some(), "unknown workflow harness");
        Ok(())
    }
}

impl Request {
    pub(super) fn check(&self) -> Result<()> {
        ensure!(self.bot.as_deref() != Some(""), "Choose a bot for this step");
        self.check_draft()
    }

    // Unassigned canvas steps can be saved, but cannot run.
    pub(super) fn check_draft(&self) -> Result<()> {
        if self.agent_type.is_some() || !self.disallowed_tools.is_empty() {
            ensure!(self.bot.is_none(), "agent types and tool restrictions require a one-off agent");
            super::agent_type::check(self)?;
        }
        if let Some(mode) = &self.isolation {
            ensure!(mode == "worktree" && self.bot.is_none(), "worktree isolation requires a one-off agent");
        }
        if let Some(bot) = &self.bot {
            ensure!(bot.is_empty() || word(bot), "Choose a bot for this step");
            ensure!(
                self.harness.is_none() && self.model.is_none() && self.effort.is_none(),
                "a bot uses its own model and effort"
            );
        }
        if let Some(harness) = &self.harness {
            ensure!(self.model.is_none(), "choose a harness or a model name");
            harness.check()?;
        } else if let Some(model) = self.model.as_deref() {
            ensure!(
                word(model) && (ALIASES.contains(&model) || model.starts_with("claude-")),
                "use harness: {{ id, model }} for a model outside Claude Code"
            );
        }
        ensure!(self.effort.as_deref().is_none_or(word), "invalid workflow effort");
        Ok(())
    }
}

pub(super) type Names = BTreeMap<String, Harness>;

pub(super) fn names(store: &Store) -> Result<Names> {
    merged_names(store.kv_read(MODEL_NAMES)?)
}

fn merged_names(raw: Option<String>) -> Result<Names> {
    let mut table = ALIASES
        .into_iter()
        .map(|name| (name.to_owned(), Harness { id: "claude".into(), model: Some(name.into()), effort: None }))
        .collect::<Names>();
    if let Some(raw) = raw {
        table.extend(serde_json::from_str::<Names>(&raw)?);
    }
    Ok(table)
}

pub(super) fn upgrade_names(tx: &rusqlite::Transaction<'_>) -> Result<Names> {
    use rusqlite::OptionalExtension as _;
    merged_names(tx.query_row("SELECT v FROM kv WHERE k=?1", [MODEL_NAMES], |row| row.get(0)).optional()?)
}

pub(crate) fn model_names(hub: &Hub, update: Option<&Value>) -> Result<Value> {
    let _gate = hub.workflows.enter();
    if let Some(value) = update {
        let saved = save_names(&hub.store, value);
        report(hub, "save", if saved.is_ok() { "saved" } else { "failed" });
        saved?;
        hub.emit_workflow(json!({"type":"workflow","change":"settings"}));
    }
    Ok(json!({"modelNames":names(&hub.store)?}))
}

pub(super) fn report(hub: &Hub, action: &str, outcome: &str) {
    crate::analytics::capture(
        hub,
        crate::analytics::Event::WorkflowModelsChecked,
        serde_json::Map::from_iter([("action".into(), action.into()), ("outcome".into(), outcome.into())]),
    );
}

fn save_names(store: &Store, value: &Value) -> Result<()> {
    let entries: Names = serde_json::from_value(value.clone())?;
    for (key, harness) in &entries {
        ensure!(ALIASES.contains(&key.as_str()), "unknown workflow model name");
        harness.check()?;
    }
    store.kv_set_stamped(MODEL_NAMES, |_| Ok(serde_json::to_string(&entries)?))
}

fn selection(request: &Request, table: &Names) -> Option<(Harness, &'static str)> {
    if let Some(harness) = &request.harness {
        return Some((harness.clone(), "harness"));
    }
    request.model.as_ref().map(|name| match table.get(name) {
        Some(pick) => (pick.clone(), "mapping"),
        None => (Harness { id: "claude".into(), model: Some(name.clone()), effort: None }, "model"),
    })
}

/// Use the run's login and command for this harness, never a command from JavaScript.
fn selected(base: &BotConfig, pick: &Harness) -> Result<BotConfig> {
    let mut current = (0..fallback::steps(base))
        .map(|n| fallback::effective(base, n))
        .find(|cfg| cfg.backend == pick.id)
        .or_else(|| {
            (pick.id != "custom")
                .then(|| fallback::on(base, &Fallback { backend: pick.id.clone(), ..Fallback::default() }))
        })
        .context("custom workflow harness is missing from the starter's chain")?;
    if let Some(model) = &pick.model
        && current.model.as_ref() != Some(model)
    {
        current.model = Some(model.clone());
        current.model_options.clear();
    }
    chain::follow(&mut current, base);
    Ok(current)
}

pub(super) fn starter(store: &Store, id: &str) -> Result<BotConfig> {
    let row = store.bot(id)?.context("workflow starter is missing")?;
    ensure!(
        !row.deleted && !row.config.is_thread() && !row.config.is_group() && !row.config.plain,
        "Choose a workflow starter that is still available"
    );
    Ok(row.config)
}

fn effort_key<'a>(catalog: &Value, entry: &'a Value, effort: &str) -> Option<&'a str> {
    entry["options"].as_array()?.iter().find_map(|option| {
        let key = option["id"].as_str()?;
        if option["kind"] != "reasoning"
            && !(option["kind"].is_null()
                && matches!(key, "effort" | "reasoning_effort" | "reasoning-effort" | "thought_level"))
        {
            return None;
        }
        codync_agent::acp::models::check_options(catalog, entry["id"].as_str(), [(key, effort)]).ok().map(|()| key)
    })
}

fn login(store: &Store, cfg: &BotConfig) -> Result<Option<bool>> {
    let backend = codync_agent::backends::agent_id(&cfg.backend);
    if let Some(id) = &cfg.login_profile {
        let profile = crate::agent::login_profiles::find(store, id)?;
        ensure!(profile.account.agent == backend, "review the workflow login profile");
        return Ok(Some(profile.account.signed_in));
    }
    Ok(codync_agent::backends::signed_in(backend))
}

pub(super) fn resolve(
    store: &Store,
    request: &Request,
    base: Option<&BotConfig>,
    table: &Names,
) -> Result<(BotConfig, &'static str, bool)> {
    request.check()?;
    let (mut cfg, source) = if let Some(bot) = &request.bot {
        (starter(store, bot)?, "bot")
    } else {
        let base = base.context("choose a workflow starter first")?;
        if let Some((pick, source)) = selection(request, table) {
            let chosen = selected(base, &pick)?;
            if login(store, &chosen)? == Some(false) && request.model.is_some() && pick.id == "claude" {
                (base.clone(), "starterFallback")
            } else {
                (chosen, source)
            }
        } else {
            (base.clone(), "default")
        }
    };
    ensure!(login(store, &cfg)? != Some(false), "sign in to the workflow agent first");
    let effort = request
        .harness
        .as_ref()
        .and_then(|h| h.effort.as_deref())
        .or(request.effort.as_deref())
        .or_else(|| request.model.as_ref().and_then(|name| table.get(name))?.effort.as_deref());
    let catalog = crate::agent::auth::kept_models(store, &cfg.backend, cfg.login_profile.as_deref());
    let catalog = catalog.as_ref().unwrap_or(&Value::Null);
    let entry = codync_agent::acp::models::listed_model(catalog, cfg.model.as_deref(), &cfg.backend);
    if cfg.model.is_some() && cfg.backend != "custom" {
        entry.context("refresh the agent's model list or choose an available model")?;
    }
    let mut default_effort = false;
    if let Some(effort) = effort {
        if let Some(key) = entry.and_then(|m| effort_key(catalog, m, effort)) {
            cfg.model_options.insert(key.into(), effort.into());
        } else {
            default_effort = true;
        }
    }
    Ok((cfg, source, default_effort))
}

pub(super) fn preview(store: &Store, request: &Request, base: Option<&BotConfig>, table: &Names) -> Result<Value> {
    let (cfg, source, default_effort) = resolve(store, request, base, table)?;
    let chain = (0..fallback::steps(&cfg))
        .map(|n| fallback::effective(&cfg, n))
        .map(|step| json!({"harness":step.backend,"model":step.model,"options":step.model_options}))
        .collect::<Vec<_>>();
    Ok(json!({"source":source,"chain":chain,"defaultEffort":default_effort,"label":request.label,"bot":request.bot}))
}

pub(crate) fn plan(hub: &Hub, body: &Value) -> Result<Value> {
    let result = inspect(hub, body);
    let outcome = match &result {
        Err(_) => "invalid",
        Ok(v) if v["steps"].as_array().is_some_and(|steps| steps.iter().any(|s| s.get("problem").is_some())) => {
            "unavailable"
        }
        Ok(_) => "ready",
    };
    report(hub, "preview", outcome);
    result
}

fn inspect(hub: &Hub, body: &Value) -> Result<Value> {
    let script = body["script"].as_str().context("script is required")?;
    let requests = super::script::requests(script)?;
    let base = body["starter"].as_str().map(|id| starter(&hub.store, id)).transpose()?;
    let table = names(&hub.store)?;
    let overrides = super::worker::Overrides::checked(body.get("overrides"), &requests)?;
    let types = if requests.iter().any(|r| r.agent_type.is_some()) {
        let file =
            body["workflowId"].as_str().map(|id| super::worker::file(&hub.store, id)).transpose()?.unwrap_or_default();
        super::agent_type::read(base.as_ref().context("choose a workflow starter first")?, &file, &requests)?
    } else {
        super::agent_type::Types::new()
    };
    let steps = requests
        .iter()
        .map(|r| {
            let (request, source) = overrides.apply(r);
            let mut step = super::agent_type::model(&types, request)
                .and_then(|request| preview(&hub.store, &request, base.as_ref(), &table))
                .unwrap_or_else(|e| json!({"label":r.label,"problem":e.to_string()}));
            if let Some(source) = source {
                step["source"] = source.into();
            }
            step
        })
        .collect::<Vec<_>>();
    Ok(json!({"steps":steps}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_uses_the_models_own_setting_and_levels() {
        let catalog = json!({"models":[{"id":"test","options":[
            {"id":"speed","kind":"speed","values":[{"id":"high"}]},
            {"id":"thought_level","kind":"reasoning","values":[{"id":"high"}]}
        ]}]});
        let entry = &catalog["models"][0];
        assert_eq!(effort_key(&catalog, entry, "high"), Some("thought_level"));
        assert_eq!(effort_key(&catalog, entry, "max"), None);
    }

    #[test]
    fn a_script_cannot_supply_a_command_or_pick_a_login() {
        for key in ["command", "loginProfile", "permissions"] {
            let value = json!({"id":"custom",key:"untrusted"});
            assert!(serde_json::from_value::<Harness>(value).is_err());
        }
    }

    #[test]
    fn conflicting_or_computed_workers_are_refused_during_preview() {
        for options in [
            "{bot:'a',model:'opus'}",
            "{bot:'a',isolation:'worktree'}",
            "{isolation:args.option}",
            "{isolation:'folder'}",
            "{model:'other'}",
            "{bot:args.id}",
            "{bot:'a',bot:'b'}",
            "{harness:{id:'codex'},model:'sonnet'}",
        ] {
            let script = format!("export const meta = {{name:'Test'}}\nreturn await agent('read', {options})");
            assert!(crate::workflows::script::requests(&script).is_err(), "{options}");
        }
    }

    #[test]
    fn a_missing_login_profile_does_not_use_the_default_account() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let starter: BotConfig =
            serde_json::from_value(json!({"id":"a","name":"A","backend":"codex","loginProfile":"removed"})).unwrap();
        assert!(resolve(&store, &Request::default(), Some(&starter), &Names::new()).is_err());
    }

    #[test]
    fn another_harness_does_not_inherit_the_starters_command() {
        let starter: BotConfig = serde_json::from_value(
            json!({"id":"a","name":"A","backend":"custom","command":"private","loginProfile":"user"}),
        )
        .unwrap();
        let next = selected(&starter, &Harness { id: "codex".into(), ..Harness::default() }).unwrap();
        assert_eq!(next.command, None);
        assert_eq!(next.login_profile, None);
        assert_eq!(next.fallbacks[0].backend, "custom");
    }
}
