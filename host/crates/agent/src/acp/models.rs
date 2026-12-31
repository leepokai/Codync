//! The models an agent offers in a session, with each model's reasoning settings, read from what the session
//! reports (`configOptions`, or the older `models`). Cursor lists each model's options only through its own
//! `cursor/list_available_models`.

use super::{Acp, text};
use crate::native::codex::config::SPEED;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio::time::Instant;

/// How long reading each model's own settings may take, within the minute a list has: Claude Code's whole list takes
/// about 14 s, and an agent can list over a thousand models (Devin), each switch a network call of its own.
const SETTINGS_BUDGET: Duration = Duration::from_secs(30);

/// The `optionsError` of a model not reached within [`SETTINGS_BUDGET`].
const UNREAD: &str = "Couldn't load model settings: the agent took too long.";

/// The catalog of `backend`'s models in `session` (a `session/new` answer), for an app's model settings:
/// `{models: [{id, name, description, options, group?}], currentModelId, defaultModelOptions, fastMode, modes}`
/// (`group`: [`group_by_provider`]). Settings that depend on the model are read by switching a session meant for this
/// alone to each model in turn: never a session that does work. Models not reached within [`SETTINGS_BUDGET`] are
/// listed without settings, each with `optionsUnread`, counted in `settingsUnread`.
pub async fn catalog(acp: &Acp, session: &Value, backend: &str) -> Result<Value> {
    let options = if backend == "cursor" {
        acp.request("cursor/list_available_models", json!({})).await.unwrap_or_default()
    } else {
        Value::Null
    };
    let mut catalog = model_catalog(session, &options, backend);
    catalog["modes"] = crate::modes::Modes::from_session(session, backend).map_or(json!([]), |m| m.catalog());
    if backend != "cursor" {
        discover_options(acp, session, &mut catalog, SETTINGS_BUDGET).await;
    }
    Ok(catalog)
}

/// Probe model-dependent settings in the disposable discovery session, never in a bot's session, for `budget` at most.
/// A model not reached keeps no settings rather than the current model's: the agent refuses to start on a level the
/// model doesn't take.
async fn discover_options(acp: &Acp, session: &Value, catalog: &mut Value, budget: Duration) {
    let Some(sid) = session["sessionId"].as_str() else { return };
    let Some(config) = model_config(session).and_then(|c| c["id"].as_str()) else { return };
    let current = catalog["currentModelId"].clone();
    let Some(models) = catalog["models"].as_array_mut() else { return };
    let deadline = Instant::now() + budget;
    let mut unread = Vec::new();
    for (index, model) in models.iter_mut().enumerate() {
        if model["id"] == current {
            continue; // Already listed with the session's own settings.
        }
        model["options"] = json!([]);
        // Nothing more is sent once the time is up: a timeout alone still sends each switch before it gives up.
        let answer = if Instant::now() < deadline {
            let params = json!({"sessionId": sid, "configId": config, "value": model["id"]});
            tokio::time::timeout_at(deadline, acp.request("session/set_config_option", params)).await.ok()
        } else {
            None
        };
        match answer {
            Some(Ok(response)) => model["options"] = json!(session_model_options(&response)),
            Some(Err(error)) => model["optionsError"] = format!("Couldn't load model settings: {error}").into(),
            None => {
                model["optionsUnread"] = true.into();
                unread.push(index);
            }
        }
    }
    if unread.is_empty() {
        return;
    }
    // An agent whose models have no settings (its list names a variant for each level) has nothing to say.
    if models.iter().any(|m| m["options"].as_array().is_some_and(|o| !o.is_empty())) {
        for &index in &unread {
            models[index]["optionsError"] = UNREAD.into();
        }
    }
    catalog["settingsUnread"] = unread.len().into();
}

/// Model-specific speed and reasoning. Session-wide Fast mode has its own control.
fn session_model_options(session: &Value) -> Vec<Value> {
    session["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| {
            o["id"] == SPEED
                || o["category"] == "thought_level"
                || (o["category"] != "mode"
                    && matches!(
                        o["id"].as_str(),
                        Some("reasoning_effort" | "reasoning-effort" | "thought_level" | "effort")
                    ))
        })
        .filter_map(parse_select_option)
        .map(|mut option| {
            if option["id"] == SPEED {
                option["kind"] = "speed".into();
                return option;
            }
            option["kind"] = "reasoning".into();
            // "default" is the agent following itself, not a level: clients show a listed level instead.
            if let Some(values) = option["values"].as_array_mut() {
                values.retain(|v| v["id"] != "default");
            }
            option
        })
        .collect()
}

/// IDs are agent-defined: use the category, with legacy conventional IDs as a fallback.
pub fn model_config(session: &Value) -> Option<&Value> {
    let options = session["configOptions"].as_array()?;
    let is_select = |v: &&Value| v["type"] == "select" || v.get("type").is_none();
    options
        .iter()
        .filter(is_select)
        .find(|v| v["category"] == "model")
        .or_else(|| options.iter().filter(is_select).find(|v| v["id"] == "model" || v["id"] == "models"))
}

/// The model the session is on, as the agent last listed it in `session` (its config options, or the older `models`).
pub fn current(session: &Value) -> Option<String> {
    model_config(session)
        .and_then(|config| text(&config["currentValue"]))
        .or_else(|| text(&session["models"]["currentModelId"]))
}

/// The model ids the agent lists, in its order.
pub fn model_ids(session: &Value) -> Vec<String> {
    let catalog = model_catalog(session, &Value::Null, "");
    catalog["models"].as_array().into_iter().flatten().filter_map(|m| text(&m["id"])).collect()
}

/// `{models: [{id, name, description, options, group?}], currentModelId, fastMode}`; `options` is
/// Cursor's `cursor/list_available_models` answer (`Null` for other agents).
fn model_catalog(session: &Value, options: &Value, backend: &str) -> Value {
    /// Each listed model, with the name of the provider it is listed under (an ACP `SessionConfigSelectGroup`).
    fn collect(options: &Value, provider: Option<&str>, out: &mut Vec<(Value, Option<String>)>) {
        for option in options.as_array().into_iter().flatten() {
            if option["options"].is_array() {
                collect(&option["options"], text(&option["name"]).or_else(|| text(&option["group"])).as_deref(), out);
            } else if let Some(id) = text(&option["value"])
                && !out.iter().any(|(v, _)| v["id"] == id)
            {
                let mut model = json!({"id": id, "name": text(&option["name"]).unwrap_or(id),
                    "description": text(&option["description"])});
                if let Some(resolved) = text(&option["resolvedModel"]) {
                    model["resolvedModel"] = resolved.into();
                }
                out.push((model, provider.map(str::to_owned)));
            }
        }
    }
    let mut models = Vec::new();
    if let Some(config) = model_config(session) {
        collect(&config["options"], None, &mut models);
    } else {
        for model in session["models"]["availableModels"].as_array().into_iter().flatten() {
            if let Some(id) = text(&model["modelId"])
                && !models.iter().any(|(v, _)| v["id"] == id)
            {
                let model = json!({"id": id, "name": text(&model["name"]).unwrap_or(id),
                    "description": text(&model["description"])});
                models.push((model, None));
            }
        }
    }
    let mut models = group_by_provider(models, backend);
    let initial_options = session_model_options(session);
    for model in &mut models {
        let own = model_options(options, model["id"].as_str().unwrap_or_default());
        model["options"] = json!(if options.is_null() { initial_options.clone() } else { own });
    }
    json!({"models": models, "currentModelId": current(session),
        "defaultModelOptions": true,
        "fastMode": crate::config::fast_mode_config(session).is_some()})
}

/// The models with those of one provider together, each with its `group`: `{name, model, label}`, the provider a picker
/// puts it under, what the row there calls it, and what it's called where no heading says the provider (the closed
/// chip: that name, with the provider where another one has a model of the same name). Providers keep the agent's
/// order, models under none come first, and a list with one provider has no groups. The provider is the group the
/// agent lists the model under, or what `OpenCode` (and its fork Kilo) writes before the model in a flat list's names
/// (`OpenRouter / GPT-5.4`). `name` stays as the agent gives it.
fn group_by_provider(models: Vec<(Value, Option<String>)>, backend: &str) -> Vec<Value> {
    let in_names = matches!(crate::backends::agent_id(backend), "opencode" | "kilo");
    let mut providers: Vec<String> = Vec::new();
    // Each model with its provider's place in `providers` and its name there.
    let mut placed: Vec<(Value, Option<(usize, String)>)> = Vec::with_capacity(models.len());
    for (model, provider) in models {
        let name = model["name"].as_str().unwrap_or_default();
        let (provider, short) = match name.split_once(" / ").filter(|_| in_names && provider.is_none()) {
            Some((provider, short)) => (Some(provider.trim().to_owned()), short.trim()),
            None => (provider, name),
        };
        let place = provider.map(|provider| {
            let at = providers.iter().position(|p| *p == provider).unwrap_or_else(|| {
                providers.push(provider);
                providers.len() - 1
            });
            (at, short.to_owned())
        });
        placed.push((model, place));
    }
    if providers.len() < 2 {
        return placed.into_iter().map(|(model, _)| model).collect();
    }
    placed.sort_by_key(|(_, place)| place.as_ref().map(|(at, _)| *at));
    let mut uses: HashMap<String, usize> = HashMap::new();
    for (model, place) in &placed {
        let short = place.as_ref().map_or_else(|| model["name"].as_str().unwrap_or_default(), |(_, short)| short);
        *uses.entry(short.to_owned()).or_default() += 1;
    }
    let grouped = placed.into_iter().map(|(mut model, place)| {
        if let Some((at, short)) = place {
            let provider = &providers[at];
            let label = if uses[&short] > 1 { format!("{short} · {provider}") } else { short.clone() };
            model["group"] = json!({"name": provider, "model": short, "label": label});
        }
        model
    });
    grouped.collect()
}

/// How many providers a [`catalog`] lists its models under (0: it has no groups).
pub fn provider_count(catalog: &Value) -> usize {
    let models = catalog["models"].as_array().into_iter().flatten();
    models.filter_map(|m| m["group"]["name"].as_str()).collect::<HashSet<_>>().len()
}

/// One model's options as `[{id, name, values: [{id, name}], default}]`, from Cursor's
/// `{models: [{value, configOptions}]}` (ACP select config options).
fn model_options(options: &Value, model: &str) -> Vec<Value> {
    let entry = options["models"].as_array().into_iter().flatten().find(|m| m["value"] == model);
    entry.and_then(|m| m["configOptions"].as_array()).into_iter().flatten().filter_map(parse_select_option).collect()
}

/// Cursor names a model variant `grok-4.7[reasoning_effort=high,fast=true]`: the model and its settings.
pub fn cursor_variant(model: &str) -> Option<(&str, Vec<(&str, &str)>)> {
    let (name, params) = model.strip_suffix(']')?.split_once('[')?;
    let params = params.split(',').filter(|p| !p.is_empty()).map(|p| p.split_once('=')).collect::<Option<_>>()?;
    Some((name, params))
}

/// Find a listed model without replacing a pinned Claude version by its moving alias at launch.
pub fn listed_model<'a>(catalog: &'a Value, model: Option<&str>, backend: &str) -> Option<&'a Value> {
    let id = model.or_else(|| catalog["currentModelId"].as_str())?;
    let models = catalog["models"].as_array()?;
    models.iter().find(|m| m["id"] == id).or_else(|| match backend {
        "claude" => models.iter().find(|m| m["resolvedModel"] == id),
        "cursor" => {
            let (bare, _) = cursor_variant(id)?;
            models.iter().find(|m| m["id"] == bare)
        }
        _ => None,
    })
}

/// Checks that `options` (option id → value) are ones `model` (none: the agent's current default) lists in `catalog`
/// ([`models`]), as a client's model settings offer them: reasoning, speed and Cursor's per-model options, never a mode.
// interface-text-ok: ids no app offers, told to whoever sent them
pub fn check_options<'a>(
    catalog: &Value,
    model: Option<&str>,
    options: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<()> {
    let model = model.or_else(|| catalog["currentModelId"].as_str()).unwrap_or_default();
    // A saved Cursor model carries its settings; the list names the bare model.
    let bare = cursor_variant(model).map_or(model, |(name, _)| name);
    let models = catalog["models"].as_array().map_or(&[][..], Vec::as_slice);
    let entry = models.iter().find(|m| m["id"] == model).or_else(|| models.iter().find(|m| m["id"] == bare));
    let Some(entry) = entry else {
        bail!("model {model} isn't in the agent's model list, so its settings can't be checked")
    };
    let listed = entry["options"].as_array().map_or(&[][..], Vec::as_slice);
    for (id, value) in options {
        if let Some(error) = entry["optionsError"].as_str() {
            bail!("{id} of model {model} can't be checked: {error}");
        }
        let Some(option) = listed.iter().find(|o| o["id"] == id) else {
            let ids: Vec<&str> = listed.iter().filter_map(|o| o["id"].as_str()).collect();
            bail!(
                "model {model} has no setting {id}; it has: {}",
                if ids.is_empty() { "none".into() } else { ids.join(", ") }
            );
        };
        let values: Vec<&str> =
            option["values"].as_array().into_iter().flatten().filter_map(|v| v["id"].as_str()).collect();
        if !values.contains(&value) {
            bail!("{id} must be one of: {}", values.join(", "));
        }
    }
    Ok(())
}

fn parse_select_option(option: &Value) -> Option<Value> {
    if option["type"] != "select" {
        return None;
    }
    let id = text(&option["id"])?;
    let mut values = Vec::new();
    collect_values(&option["options"], &mut values);
    if values.is_empty() {
        return None;
    }
    Some(json!({"id": id, "name": text(&option["name"]).unwrap_or(id), "values": values,
        "default": text(&option["currentValue"])}))
}

fn collect_values(options: &Value, out: &mut Vec<Value>) {
    for value in options.as_array().into_iter().flatten() {
        if value["options"].is_array() {
            collect_values(&value["options"], out);
        } else if let Some(id) = text(&value["value"])
            && !out.iter().any(|v| v["id"] == id)
        {
            out.push(json!({"id": id, "name": text(&value["name"]).unwrap_or(id)}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_unavailable_model_keeps_other_models_and_their_options() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/model_options_agent.py");
        let command = crate::shell::python(&fixture);
        let (acp, _inbox) = Acp::spawn(&command, env!("CARGO_MANIFEST_DIR"), &[]).unwrap();
        let session = json!({"sessionId": "s1", "configOptions": [{"id": "model", "category": "model",
            "type": "select", "currentValue": "first", "options": [
                {"value": "first"}, {"value": "unavailable"}, {"value": "second"}]}]});
        let catalog = catalog(&acp, &session, "test").await.unwrap();
        acp.kill().await;
        assert_eq!(catalog["models"].as_array().unwrap().len(), 3);
        assert!(catalog["models"][1]["optionsError"].as_str().unwrap().contains("model not available"));
        assert_eq!(catalog["models"][1]["options"], json!([]));
        assert_eq!(catalog["models"][2]["options"][0]["default"], "high");
        assert_eq!(catalog["defaultModelOptions"], true);
    }

    /// A session on `first` whose list goes on past the fixture's own models.
    fn long_list(effort: bool) -> Value {
        let models = ["first", "second", "hangs", "third"].map(|id| json!({"value": id}));
        let mut config = vec![json!({"id": "model", "category": "model", "type": "select", "currentValue": "first",
            "options": models})];
        if effort {
            config.push(json!({"id": "effort", "category": "thought_level", "type": "select",
                "currentValue": "medium", "options": [{"value": "medium"}, {"value": "high"}]}));
        }
        json!({"sessionId": "s1", "configOptions": config})
    }

    async fn read_within(session: &Value, budget: Duration) -> Value {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/model_options_agent.py");
        let (acp, _inbox) = Acp::spawn(&crate::shell::python(&fixture), env!("CARGO_MANIFEST_DIR"), &[]).unwrap();
        let mut catalog = model_catalog(session, &Value::Null, "test");
        discover_options(&acp, session, &mut catalog, budget).await;
        acp.kill().await;
        catalog
    }

    #[tokio::test]
    async fn a_list_too_long_to_read_keeps_every_model_and_never_lends_one_anothers_settings() {
        let catalog = read_within(&long_list(true), Duration::from_secs(5)).await;
        let models = catalog["models"].as_array().unwrap();
        assert_eq!(models.len(), 4);
        assert_eq!(models[0]["options"][0]["default"], "medium", "the session's own");
        assert_eq!(models[1]["options"][0]["default"], "high", "read in time");
        for unread in &models[2..] {
            assert_eq!(unread["options"], json!([]));
            assert!(unread["optionsError"].as_str().unwrap().contains("took too long"));
        }
        assert_eq!(catalog["settingsUnread"], 2);
    }

    #[tokio::test]
    async fn an_agent_whose_models_have_no_settings_says_nothing_about_those_it_didnt_reach() {
        let catalog = read_within(&long_list(false), Duration::ZERO).await;
        assert_eq!(catalog["settingsUnread"], 3);
        assert!(catalog["models"].as_array().unwrap().iter().all(|m| m["optionsError"].is_null()));
        assert_eq!(catalog["models"][1]["optionsUnread"], true, "a list kept earlier may know its settings");
    }

    #[test]
    fn a_pinned_claude_model_uses_only_its_advertised_alias() {
        let session = json!({"configOptions":[{"category":"model","type":"select","id":"model",
            "options":[{"value":"haiku","resolvedModel":"claude-haiku-5-5"}]}]});
        let catalog = model_catalog(&session, &Value::Null, "claude");
        for name in ["haiku", "claude-haiku-5-5"] {
            assert_eq!(listed_model(&catalog, Some(name), "claude").unwrap()["id"], "haiku");
        }
        assert!(listed_model(&catalog, Some("claude-haiku-5-4"), "claude").is_none());
        assert!(listed_model(&catalog, Some("claude-haiku-5-5"), "pi").is_none());
    }

    #[test]
    fn options_are_checked_against_their_models_list() {
        let catalog = json!({"currentModelId": "opus", "models": [
            {"id": "opus", "options": [{"id": "effort", "values": [{"id": "low"}, {"id": "high"}]}]},
            {"id": "haiku", "options": []}, {"id": "late", "options": [], "optionsError": UNREAD}]});
        let check =
            |model, id: &str, value: &str| check_options(&catalog, model, [(id, value)]).map_err(|e| e.to_string());
        assert!(check(None, "effort", "high").is_ok(), "the default model's");
        assert_eq!(check(Some("opus"), "effort", "max").unwrap_err(), "effort must be one of: low, high");
        assert_eq!(check(Some("opus"), "mode", "plan").unwrap_err(), "model opus has no setting mode; it has: effort");
        assert_eq!(
            check(Some("haiku"), "effort", "low").unwrap_err(),
            "model haiku has no setting effort; it has: none"
        );
        assert!(check(Some("late"), "effort", "low").unwrap_err().contains("took too long"), "not read, not missing");
        assert!(check(Some("gpt"), "effort", "low").unwrap_err().contains("isn't in the agent's model list"));
        assert!(check_options(&catalog, Some("gpt"), []).is_err(), "an unknown model");
        // A saved Cursor model carries its settings; the list has the bare one.
        assert!(check(Some("opus[effort=low,fast=true]"), "effort", "high").is_ok(), "a saved Cursor model");
    }

    #[test]
    fn speed_keeps_standard_and_does_not_become_an_effort_level() {
        let options = session_model_options(&json!({"configOptions":[{"id":"codex_service_tier","name":"Speed",
            "type":"select","currentValue":"default","options":[{"value":"default","name":"Standard"},
            {"value":"priority","name":"Fast"}]}]}));
        assert_eq!(options[0]["kind"], "speed");
        assert_eq!(options[0]["values"][0]["id"], "default");
        assert_eq!(options[0]["values"][1]["id"], "priority");
    }

    #[test]
    fn reasoning_catalog_preserves_defaults_and_grouped_levels_without_permission_options() {
        let session = json!({"models": {"currentModelId": "opus", "availableModels": [{"modelId": "opus"}]},
        "configOptions": [
            {"id": "effort", "category": "thought_level", "type": "select", "currentValue": "high",
             "options": [{"group": "levels", "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]}]},
            {"id": "mode", "category": "mode", "type": "select", "options": [{"value": "bypassPermissions"}]},
            {"id": "fast", "type": "boolean"}
        ]});
        let catalog = model_catalog(&session, &Value::Null, "test");
        let options = catalog["models"][0]["options"].as_array().unwrap();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0]["id"], "effort");
        assert_eq!(options[0]["default"], "high");
        assert_eq!(options[0]["values"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn model_catalog_reads_grouped_config_and_preserves_agent_ids() {
        let session = json!({"configOptions": [{
            "id": "provider-model", "category": "model", "type": "select", "currentValue": "m2",
            "options": [{"group": "a", "options": [
                {"value": "m1", "name": "First"}, {"value": "m2", "name": "Second"},
                {"value": "m1", "name": "Duplicate"}
            ]}]
        }], "models": {"availableModels": [{"modelId": "legacy", "name": "Legacy"}]}});
        assert_eq!(model_config(&session).unwrap()["id"], "provider-model");
        let result = model_catalog(&session, &Value::Null, "test");
        assert_eq!(result["currentModelId"], "m2");
        assert_eq!(result["models"].as_array().unwrap().len(), 2);
        assert_eq!(result["models"][0]["id"], "m1");
        assert_eq!(result["models"][1]["name"], "Second");
        assert_eq!(result["models"][1]["options"], json!([]));
        assert_eq!(model_ids(&session), ["m1", "m2"]);
    }

    #[test]
    fn model_catalog_reads_legacy_and_missing_lists() {
        let result = model_catalog(
            &json!({"models": {
                "currentModelId": "a", "availableModels": [
                    {"modelId": "a", "name": "Agent model", "description": "Available here"},
                    {"name": "No ID"}
                ]
            }}),
            &Value::Null,
            "test",
        );
        assert_eq!(result["models"].as_array().unwrap().len(), 1);
        assert_eq!(result["models"][0]["description"], "Available here");
        assert_eq!(
            model_catalog(&json!({}), &Value::Null, "test"),
            json!({"models": [], "currentModelId": null, "fastMode": false, "defaultModelOptions": true})
        );
    }

    #[test]
    fn model_catalog_adds_cursor_model_options() {
        let session = json!({"configOptions": [{"id": "model", "category": "model", "type": "select",
            "currentValue": "grok-4.7", "options": [{"value": "grok-4.7", "name": "Grok 4.7"}, {"value": "auto"}]}]});
        let listed = json!({"models": [{"value": "grok-4.7", "name": "Grok 4.7", "configOptions": [
            {"id": "reasoning_effort", "name": "Reasoning", "category": "thought_level", "type": "select",
             "currentValue": "high", "options": [{"value": "medium", "name": "Medium"}, {"value": "high", "name": "High"}]},
            {"id": "fast", "type": "select", "currentValue": "true", "options": [{"value": "false", "name": "Off"}, {"value": "true"}]},
            {"id": "verbose", "type": "boolean"}
        ]}]});
        let result = model_catalog(&session, &listed, "cursor");
        assert_eq!(
            result["models"][0]["options"],
            json!([
                {"id": "reasoning_effort", "name": "Reasoning", "default": "high",
                 "values": [{"id": "medium", "name": "Medium"}, {"id": "high", "name": "High"}]},
                {"id": "fast", "name": "fast", "default": "true",
                 "values": [{"id": "false", "name": "Off"}, {"id": "true", "name": "true"}]}
            ])
        );
        assert_eq!(result["models"][1]["options"], json!([]));
    }

    #[test]
    fn model_config_prefers_category_and_ignores_unknown_types() {
        let session = json!({"configOptions": [
            {"id": "model", "type": "boolean"},
            {"id": "models", "type": "select"},
            {"id": "engine", "category": "model", "type": "select"}
        ]});
        assert_eq!(model_config(&session).unwrap()["id"], "engine");
        assert!(model_config(&json!({"configOptions": [{"id": "model", "type": "boolean"}]})).is_none());
    }

    fn names(catalog: &Value) -> Vec<[&str; 4]> {
        catalog["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                let group = &m["group"];
                [&m["name"], &group["name"], &group["model"], &group["label"]].map(|v| v.as_str().unwrap_or("-"))
            })
            .collect()
    }

    #[test]
    fn models_listed_under_several_providers_keep_them_as_groups() {
        let list = |options: Value| json!({"configOptions": [{"id": "model", "category": "model", "type": "select", "options": options}]});
        let session = list(json!([
            {"group": "or", "name": "OpenRouter", "options": [{"value": "or/gpt", "name": "GPT-5.4"},
                {"value": "or/glm", "name": "GLM-5"}]},
            {"group": "deepseek", "options": [{"value": "ds/v4", "name": "V4"}]},
            {"value": "auto", "name": "Auto"},
            {"value": "v4", "name": "V4"},
            {"group": "openai", "name": "OpenAI", "options": [{"value": "gpt", "name": "GPT-5.4"}]}
        ]));
        let catalog = model_catalog(&session, &Value::Null, "deepseek-harness");
        assert_eq!(
            names(&catalog),
            [
                ["Auto", "-", "-", "-"],
                ["V4", "-", "-", "-"],
                ["GPT-5.4", "OpenRouter", "GPT-5.4", "GPT-5.4 · OpenRouter"],
                ["GLM-5", "OpenRouter", "GLM-5", "GLM-5"],
                ["V4", "deepseek", "V4", "V4 · deepseek"],
                ["GPT-5.4", "OpenAI", "GPT-5.4", "GPT-5.4 · OpenAI"],
            ]
        );
        assert_eq!(provider_count(&catalog), 3);
        let one = list(json!([{"group": "openai", "name": "OpenAI", "options": [{"value": "a"}, {"value": "b"}]}]));
        let one = model_catalog(&one, &Value::Null, "deepseek-harness");
        assert!(one["models"].as_array().unwrap().iter().all(|m| m.get("group").is_none()), "one provider: {one}");
        assert_eq!(provider_count(&one), 0);
    }

    #[test]
    fn opencodes_flat_names_are_read_as_provider_and_model() {
        let session = json!({"configOptions": [{"id": "model", "category": "model", "type": "select", "options": [
            {"value": "openrouter/z-ai/glm-5", "name": "OpenRouter / Z.ai / GLM-5"},
            {"value": "opencode/pickle", "name": "OpenCode Zen / Big Pickle"},
            {"value": "openrouter/gpt", "name": "OpenRouter / GPT-5.4"}]}]});
        assert_eq!(
            names(&model_catalog(&session, &Value::Null, "opencode")),
            [
                ["OpenRouter / Z.ai / GLM-5", "OpenRouter", "Z.ai / GLM-5", "Z.ai / GLM-5"],
                ["OpenRouter / GPT-5.4", "OpenRouter", "GPT-5.4", "GPT-5.4"],
                ["OpenCode Zen / Big Pickle", "OpenCode Zen", "Big Pickle", "Big Pickle"],
            ]
        );
        let other = model_catalog(&session, &Value::Null, "claude");
        assert!(other["models"][0].get("group").is_none(), "another agent's name is only a name");
    }
}
