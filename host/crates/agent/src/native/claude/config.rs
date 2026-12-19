//! A session's permission modes and config options (model, effort, Fast mode) in ACP's terms, from what Claude Code
//! says when it starts (its `initialize` answer: `models`, `current_permission_mode`, `fast_mode_state`).

use serde_json::{Value, json};

/// The config options' ids, as Claude's ACP adapter named them (Codync's host reads `fast` as Fast mode).
pub const MODEL: &str = "model";
pub const EFFORT: &str = "effort";
pub const FAST: &str = "fast";
pub const MODE: &str = "mode";

const FAST_DESCRIPTION: &str = "Faster responses on supported models";

/// A model Claude Code takes: what to ask its `set_model` for, and the listed model that becomes the session's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub ask: String,
    pub listed: String,
}

/// What a session runs with now.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Claude Code's model list (`initialize`'s `models`).
    models: Vec<Value>,
    pub model: String,
    pub effort: Option<String>,
    pub fast: bool,
    /// Why Claude Code turned Fast mode off, in its own code (`extra_usage_disabled`…).
    pub fast_refused: Option<String>,
    pub mode: String,
    bypass_allowed: bool,
}

impl Config {
    /// The configuration Claude Code started with.
    pub fn from_initialize(init: &Value, bypass_allowed: bool) -> Self {
        let models = init["models"].as_array().cloned().unwrap_or_default();
        let model = models.first().and_then(|m| m["value"].as_str()).unwrap_or("default").to_owned();
        let mut config = Self {
            models,
            model,
            effort: None,
            fast: init["fast_mode_state"].as_str().is_some_and(|s| s != "off"),
            fast_refused: None,
            mode: init["current_permission_mode"].as_str().unwrap_or("default").to_owned(),
            bypass_allowed,
        };
        config.fast_reason(init["fast_mode_disabled_reason"].as_str());
        config
    }

    /// Notes Claude Code's reason for Fast mode being off; the ones that describe the default aren't refusals.
    pub fn fast_reason(&mut self, reason: Option<&str>) {
        self.fast_refused = reason.filter(|r| !matches!(*r, "sdk_opt_in_required" | "pending")).map(str::to_owned);
    }

    fn current(&self) -> Option<&Value> {
        self.models.iter().find(|m| m["value"] == self.model.as_str())
    }

    /// Whether `model` is one Claude Code listed: by its value, by the model it resolves to, or, for a family alias
    /// (`fable`) Claude Code no longer lists, by the newest listed model of that family (an older pinned one,
    /// `claude-fable-5-1`, can be listed too, and the alias isn't that one). A resumed session lists the model its
    /// alias resolved to in the alias's place (`claude-fable-5-2` for `fable`, 2.1.352), while a new one lists only
    /// the alias. Matched that way, the alias goes to Claude Code as it is, which resolves it itself (its `set_model`
    /// takes `fable` there).
    pub fn knows(&self, model: &str) -> Option<Known> {
        let value = |m: &Value| m["value"].as_str().map(str::to_owned);
        if let Some(listed) = self.models.iter().find(|m| m["value"] == model || m["resolvedModel"] == model) {
            return value(listed).map(|listed| Known { ask: listed.clone(), listed });
        }
        // Reversed, so of two equal ranks `max_by_key` (which keeps the last) returns the first listed.
        let newest =
            self.models.iter().rev().filter_map(|m| Some((family_rank(m, model)?, m))).max_by_key(|(r, _)| r.clone());
        let listed = newest.and_then(|(_, m)| value(m))?;
        Some(Known { listed, ask: model.to_owned() })
    }

    /// Whether `level` is an effort the current model takes.
    pub fn takes_effort(&self, level: &str) -> bool {
        self.efforts().iter().any(|e| e == level)
    }

    fn efforts(&self) -> Vec<String> {
        let levels = self.current().map(|m| &m["supportedEffortLevels"]);
        levels.and_then(Value::as_array).into_iter().flatten().filter_map(|l| l.as_str().map(str::to_owned)).collect()
    }

    /// The permission modes the session offers.
    pub fn modes(&self) -> Vec<Value> {
        let mut modes = vec![
            json!({"id": "default", "name": "Manual", "description": "Always ask before making changes"}),
            json!({"id": "acceptEdits", "name": "Accept edits", "description": "Automatically accept all file edits"}),
            json!({"id": "plan", "name": "Plan", "description": "Create a plan before making changes"}),
        ];
        if self.current().is_none_or(|m| m["supportsAutoMode"] == true) {
            modes.push(json!({"id": "auto", "name": "Auto", "description": "Claude handles permission decisions"}));
        }
        if self.bypass_allowed {
            modes.push(json!({"id": "bypassPermissions", "name": "Bypass permissions",
                "description": "Accepts all permissions"}));
        }
        modes
    }

    /// The session's `modes` and `configOptions`, as a session's answer carries them.
    pub fn session_fields(&self) -> Value {
        json!({
            "modes": {"currentModeId": self.mode, "availableModes": self.modes()},
            "configOptions": self.options(),
        })
    }

    /// ACP's `configOptions`: the mode, the model, its effort and Fast mode where the model has them.
    pub fn options(&self) -> Vec<Value> {
        let mode_options: Vec<Value> = self
            .modes()
            .into_iter()
            .map(|m| json!({"value": m["id"], "name": m["name"], "description": m["description"]}))
            .collect();
        let models: Vec<Value> = self
            .models
            .iter()
            .map(|m| json!({"value": m["value"], "name": m["displayName"], "description": m["description"]}))
            .collect();
        let mut options = vec![
            json!({"id": MODE, "name": "Mode", "category": "mode", "type": "select", "currentValue": self.mode,
                "options": mode_options}),
            json!({"id": MODEL, "name": "Model", "category": "model", "type": "select", "currentValue": self.model,
                "options": models}),
        ];
        let efforts = self.efforts();
        if !efforts.is_empty() {
            let current = self.effort.clone().unwrap_or_else(|| default_effort(&efforts));
            let levels: Vec<Value> = efforts.iter().map(|l| json!({"value": l, "name": capitalized(l)})).collect();
            options.push(json!({"id": EFFORT, "name": "Effort", "category": "thought_level", "type": "select",
                "currentValue": current, "options": levels}));
        }
        if self.current().is_some_and(|m| m["supportsFastMode"] == true) {
            let description = match &self.fast_refused {
                Some(why) => format!("{FAST_DESCRIPTION} — {}", fast_explanation(why)),
                None => FAST_DESCRIPTION.to_owned(),
            };
            options.push(json!({"id": FAST, "name": "Fast mode", "category": "model_config", "type": "select",
                "description": description, "currentValue": if self.fast { "on" } else { "off" },
                "options": [{"value": "off", "name": "Off"}, {"value": "on", "name": "On"}]}));
        }
        options
    }
}

/// How well a listed model stands for the family `alias` names (`claude-fable-5-2` for `fable`), higher being better:
/// one whose own value is of the family before one that only resolves to it (`default`), then the newer version.
/// Only a bare family name (lowercase letters) is an alias: a full id must be listed as it is.
fn family_rank(listed: &Value, alias: &str) -> Option<(bool, Vec<u64>)> {
    if alias.is_empty() || !alias.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let prefix = format!("claude-{alias}-");
    let version = |id: &Value| id.as_str()?.strip_prefix(&prefix).map(version);
    version(&listed["value"]).map(|v| (true, v)).or_else(|| version(&listed["resolvedModel"]).map(|v| (false, v)))
}

/// The numbers a model id ends in (`5-2`, `4-5-20251001`), to compare two versions of a family.
fn version(suffix: &str) -> Vec<u64> {
    suffix.split('-').map_while(|part| part.parse().ok()).collect()
}

/// Claude Code's own default where the user set none.
fn default_effort(levels: &[String]) -> String {
    if levels.iter().any(|l| l == "medium") { "medium".to_owned() } else { levels[0].clone() }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// What a person reads for Claude Code's `fast_mode_disabled_reason`.
fn fast_explanation(reason: &str) -> String {
    match reason {
        "free" => "not available on the free plan".to_owned(),
        "extra_usage_disabled" => "requires extra usage to be enabled for this account".to_owned(),
        "model_not_allowed" => "not available for the selected model".to_owned(),
        "not_first_party" => "not available on this API provider".to_owned(),
        "disabled_by_env" => "disabled by environment configuration".to_owned(),
        "network_error" => "eligibility could not be verified (network error)".to_owned(),
        "preference" => "not enabled for your organization or API gateway".to_owned(),
        other => format!("not available ({other})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init() -> Value {
        json!({"current_permission_mode": "default", "fast_mode_state": "off",
            "fast_mode_disabled_reason": "sdk_opt_in_required", "models": [
            {"value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)",
             "supportedEffortLevels": ["low", "medium", "high"], "supportsFastMode": true, "supportsAutoMode": true},
            {"value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku",
             "supportedEffortLevels": [], "supportsAutoMode": false}]})
    }

    #[test]
    fn the_options_are_the_ones_codyncs_host_reads() {
        let config = Config::from_initialize(&init(), true);
        let session = config.session_fields();
        assert_eq!(crate::config::fast_mode_config(&session).expect("fast")["currentValue"], "off");
        assert!(crate::config::fast_mode_refusal(crate::config::fast_mode_config(&session).expect("fast")).is_none());
        let modes = config.modes();
        let ids: Vec<&str> = modes.iter().filter_map(|m| m["id"].as_str()).collect();
        assert_eq!(ids, ["default", "acceptEdits", "plan", "auto", "bypassPermissions"]);
        let effort = session["configOptions"].as_array().expect("options").iter().find(|o| o["id"] == EFFORT);
        assert_eq!(effort.expect("effort")["currentValue"], "medium");
        assert_eq!(config.knows("claude-haiku-5-5").map(|k| k.listed).as_deref(), Some("haiku"));
    }

    /// Claude Code 2.1.352's lists: a new session lists the alias `fable`, a resumed one the model it resolved to.
    fn listing(fable: &Value) -> Config {
        let models = json!([
            {"value": "default", "resolvedModel": "claude-opus-5-5"},
            {"value": "opus", "resolvedModel": "claude-opus-5-5"},
            fable.clone(),
            {"value": "sonnet", "resolvedModel": "claude-sonnet-5-5"},
            {"value": "claude-fable-5-1"},
            {"value": "claude-haiku-4-5-20251001"}]);
        Config::from_initialize(&json!({"models": models}), false)
    }

    fn known(ask: &str, listed: &str) -> Known {
        Known { ask: ask.into(), listed: listed.into() }
    }

    #[test]
    fn fable_and_its_model_id_are_the_same_model_in_a_new_and_a_resumed_session() {
        let new = listing(&json!({"value": "fable", "resolvedModel": "claude-fable-5-2"}));
        assert_eq!(new.knows("fable"), Some(known("fable", "fable")));
        assert_eq!(new.knows("claude-fable-5-2"), Some(known("fable", "fable")));
        let resumed = listing(&json!({"value": "claude-fable-5-2"}));
        assert_eq!(resumed.knows("fable"), Some(known("fable", "claude-fable-5-2")));
        assert_eq!(resumed.knows("claude-fable-5-2"), Some(known("claude-fable-5-2", "claude-fable-5-2")));
        assert_eq!(resumed.knows("claude-fable-5-1"), Some(known("claude-fable-5-1", "claude-fable-5-1")));
    }

    #[test]
    fn an_unlisted_alias_is_the_newest_model_of_its_family_not_the_first_listed() {
        let models = json!([
            {"value": "default", "resolvedModel": "claude-fable-5-2"},
            {"value": "claude-fable-5-1"},
            {"value": "claude-fable-5-2"},
            {"value": "claude-fable-4-5-20251001"}]);
        let resumed = Config::from_initialize(&json!({"models": models}), false);
        assert_eq!(resumed.knows("fable"), Some(known("fable", "claude-fable-5-2")));
    }

    #[test]
    fn an_alias_only_the_default_resolves_to_is_the_default() {
        let models = json!([{"value": "default", "resolvedModel": "claude-fable-5-2"}, {"value": "opus"}]);
        let resumed = Config::from_initialize(&json!({"models": models}), false);
        assert_eq!(resumed.knows("fable"), Some(known("fable", "default")));
    }

    #[test]
    fn a_model_claude_code_never_listed_stays_unknown() {
        let resumed = listing(&json!({"value": "claude-fable-5-2"}));
        for missing in ["mythos", "claude-fable-6", "claude-mythos-1", "fable[1m]", "gpt-5.5", "", "claude"] {
            assert_eq!(resumed.knows(missing), None, "{missing}");
        }
    }

    #[test]
    fn a_model_without_auto_mode_or_effort_offers_neither() {
        let mut config = Config::from_initialize(&init(), false);
        config.model = "haiku".into();
        let modes = config.modes();
        let ids: Vec<&str> = modes.iter().filter_map(|m| m["id"].as_str()).collect();
        assert_eq!(ids, ["default", "acceptEdits", "plan"]);
        assert!(!config.options().iter().any(|o| o["id"] == EFFORT || o["id"] == FAST));
    }

    #[test]
    fn a_refused_fast_mode_says_why_where_the_host_reads_it() {
        let mut config = Config::from_initialize(&init(), true);
        config.fast_reason(Some("extra_usage_disabled"));
        let session = config.session_fields();
        let fast = crate::config::fast_mode_config(&session).expect("fast");
        assert_eq!(
            crate::config::fast_mode_refusal(fast).as_deref(),
            Some("requires extra usage to be enabled for this account")
        );
    }
}
