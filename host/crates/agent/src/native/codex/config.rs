//! A Codex session's modes and config options in ACP's terms: Codex's approval presets (codex-acp's ids kept, so a
//! bot's saved mode still names one), the models `model/list` gives, and the model's reasoning effort. A thread opens
//! in whatever Codex's own config gives it; one that matches no preset lists as [`CUSTOM`].

use serde_json::{Value, json};

pub const MODE: &str = "mode";
pub const MODEL: &str = "model";
pub const SPEED: &str = "codex_service_tier";
pub const EFFORT: &str = "reasoning_effort";

/// The mode a thread is in when Codex's config opened it in no preset (another approval policy, say): listed only on
/// such a session, so it shows the mode it really runs in and can go back to it (Ask me, or after a ceiling's turn).
/// Clients don't offer it ([`crate::modes::Modes::catalog`]): Ask me is that choice on every session.
pub const CUSTOM: &str = crate::modes::CODEX_CUSTOM;

/// The `approvalsReviewer` with which Codex asks the user, not a reviewer of its own.
pub const ASKS_USER: &str = "user";

/// One approval preset: how Codex asks, who reviews what it asks, and its sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    description: &'static str,
    /// `approvalPolicy`.
    pub approval: &'static str,
    /// `approvalsReviewer`.
    pub reviewer: &'static str,
    /// `sandbox` on `thread/start`.
    pub sandbox: &'static str,
}

pub const PRESETS: [Preset; 4] = [
    Preset {
        id: "read-only",
        name: "Read-only",
        description: "Codex can read files in the workspace; editing or going online asks first",
        approval: "on-request",
        reviewer: ASKS_USER,
        sandbox: "read-only",
    },
    Preset {
        id: "workspace",
        name: "Default",
        description: "Codex edits files in the workspace and runs commands; going online or editing other files asks first",
        approval: "on-request",
        reviewer: ASKS_USER,
        sandbox: "workspace-write",
    },
    Preset {
        id: "agent",
        name: "Auto review",
        description: "Only ask for actions detected as potentially unsafe",
        approval: "on-request",
        reviewer: "auto_review",
        sandbox: "workspace-write",
    },
    Preset {
        id: "agent-full-access",
        name: "Full access",
        description: "Codex edits files anywhere and goes online without asking",
        approval: "never",
        reviewer: ASKS_USER,
        sandbox: "danger-full-access",
    },
];

impl Preset {
    pub fn by_id(id: &str) -> Option<Self> {
        PRESETS.into_iter().find(|p| p.id == id)
    }

    /// The preset a thread runs in, from its approval policy, reviewer and sandbox as Codex reports them on opening
    /// it; `None` when they match none (Codex's config set something else).
    pub fn of(opened: &Value) -> Option<Self> {
        let sandbox = opened["sandbox"]["type"].as_str();
        PRESETS.into_iter().find(|p| {
            opened["approvalPolicy"] == p.approval
                && sandbox == Some(p.policy_type())
                // Codex asks nobody under `never`, so whoever would review doesn't matter.
                && (p.approval == "never" || opened["approvalsReviewer"] == p.reviewer)
        })
    }

    /// Whether `other` differs from it in who reviews what Codex asks, at most.
    pub fn differs_in_reviewer_only(self, other: Self) -> bool {
        self.approval == other.approval && self.sandbox == other.sandbox
    }

    /// The `type` of its `sandboxPolicy`.
    fn policy_type(self) -> &'static str {
        match self.sandbox {
            "read-only" => "readOnly",
            "danger-full-access" => "dangerFullAccess",
            _ => "workspaceWrite",
        }
    }

    /// `turn/start`'s `sandboxPolicy` for it: none of Codex's own inside the app's sandbox (Seatbelt can't nest), else
    /// the one the thread `opened` with where it is of the same type, so the writable folders and network access
    /// Codex's config gave it stay.
    fn sandbox_policy(self, opened: &Value) -> Value {
        if crate::footprint::outer_sandbox() {
            return json!({"type": "dangerFullAccess"});
        }
        if opened["type"] == self.policy_type() { opened.clone() } else { json!({"type": self.policy_type()}) }
    }
}

/// `turn/start`'s `approvalPolicy`, `approvalsReviewer` and `sandboxPolicy` that put a thread in a mode; those Codex
/// didn't report are left out.
fn mode_params(approval: &Value, reviewer: &Value, sandbox: &Value) -> Value {
    let fields = [("approvalPolicy", approval), ("approvalsReviewer", reviewer), ("sandboxPolicy", sandbox)];
    Value::Object(fields.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_owned(), v.clone())).collect())
}

/// What a session runs with now.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// `model/list`'s models.
    models: Vec<Value>,
    pub model: String,
    pub effort: Option<String>,
    pub speed: Option<String>,
    inherited_speed: Option<String>,
    /// `None`: the thread is in the [`CUSTOM`] mode it opened in.
    pub mode: Option<Preset>,
    /// The sandbox policy the thread opened with.
    opened_sandbox: Value,
    /// What puts the thread back in the [`CUSTOM`] mode it opened in ([`mode_params`]); `None` when it opened in a
    /// preset.
    custom: Option<Value>,
}

impl Config {
    /// From the answer that opened the thread and the model list.
    pub fn new(opened: &Value, models: Vec<Value>) -> Self {
        Self {
            models,
            model: opened["model"].as_str().unwrap_or_default().to_owned(),
            speed: None,
            inherited_speed: opened["serviceTier"].as_str().map(str::to_owned),
            effort: opened["reasoningEffort"].as_str().map(str::to_owned),
            mode: Preset::of(opened),
            opened_sandbox: opened["sandbox"].clone(),
            custom: Preset::of(opened)
                .is_none()
                .then(|| mode_params(&opened["approvalPolicy"], &opened["approvalsReviewer"], &opened["sandbox"])),
        }
    }

    /// Puts the thread in mode `id`: what `turn/start` sends for it ([`mode_params`]), `None` for a mode it lacks.
    pub fn switch(&mut self, id: &str) -> Option<Value> {
        if id == CUSTOM {
            let params = self.custom.clone()?;
            self.mode = None;
            return Some(params);
        }
        let preset = Preset::by_id(id)?;
        self.mode = Some(preset);
        let sandbox = preset.sandbox_policy(&self.opened_sandbox);
        Some(mode_params(&Value::from(preset.approval), &Value::from(preset.reviewer), &sandbox))
    }

    /// The modes it lists: Codex's presets, and [`CUSTOM`] when the thread opened in it.
    fn modes(&self) -> Vec<Value> {
        let mut modes: Vec<Value> =
            PRESETS.iter().map(|p| json!({"id": p.id, "name": p.name, "description": p.description})).collect();
        if self.custom.is_some() {
            modes.push(json!({"id": CUSTOM, "name": "Custom", "description": "As Codex's config.toml sets it"}));
        }
        modes
    }

    fn mode_id(&self) -> &'static str {
        self.mode.map_or(CUSTOM, |p| p.id)
    }

    fn current(&self) -> Option<&Value> {
        self.models.iter().find(|m| m["model"] == self.model.as_str() || m["id"] == self.model.as_str())
    }

    /// An empty listing cannot establish that a saved model disappeared.
    pub fn has_catalog(&self) -> bool {
        self.models.iter().any(|m| m["model"].as_str().is_some_and(|name| !name.is_empty()))
    }

    /// The model `id` names, by its id or model name.
    pub fn knows(&self, id: &str) -> Option<String> {
        if !id.is_empty() && id == self.model {
            return Some(self.model.clone());
        }
        let model = self.models.iter().find(|m| m["id"] == id || m["model"] == id)?;
        model["model"].as_str().map(str::to_owned)
    }

    fn tiers(model: &Value) -> impl Iterator<Item = (&str, &Value)> {
        model["serviceTiers"].as_array().into_iter().flatten().filter_map(|tier| {
            let id = tier["id"].as_str()?;
            (!id.is_empty() && id != "default").then_some((id, tier))
        })
    }

    /// Only the current account's advertised tiers. Standard is the protocol's explicit reset.
    fn speeds(&self) -> Vec<Value> {
        let mut choices = vec![json!({"value":"default","name":"Standard"})];
        for (id, tier) in self.current().into_iter().flat_map(Self::tiers) {
            if choices.iter().any(|c| c["value"] == id) {
                continue;
            }
            choices.push(json!({"value":id,"name":tier["name"].as_str().unwrap_or(id),
                "description":tier["description"]}));
        }
        choices
    }

    pub fn takes_speed(&self, id: &str) -> bool {
        id == "default" || self.current().into_iter().flat_map(Self::tiers).any(|(value, _)| value == id)
    }

    fn efforts(&self) -> Vec<&Value> {
        self.current().and_then(|m| m["supportedReasoningEfforts"].as_array()).into_iter().flatten().collect()
    }

    pub fn takes_effort(&self, effort: &str) -> bool {
        self.efforts().iter().any(|e| e["reasoningEffort"] == effort)
    }

    /// The `modes` and `configOptions` a session's answer carries.
    pub fn session_fields(&self) -> Value {
        json!({
            "modes": {"currentModeId": self.mode_id(), "availableModes": self.modes()},
            "configOptions": self.options(),
            "codyncHasSpeedTiers": self.models.iter().any(|m| m["hidden"] != true && Self::tiers(m).next().is_some()),
        })
    }

    /// ACP's `configOptions`: the preset, the model, and its reasoning effort where it has more than one.
    pub fn options(&self) -> Vec<Value> {
        let presets: Vec<Value> = self
            .modes()
            .into_iter()
            .map(|m| json!({"value": m["id"], "name": m["name"], "description": m["description"]}))
            .collect();
        let mut models: Vec<Value> = self
            .models
            .iter()
            .filter(|m| m["hidden"] != true || m["model"] == self.model.as_str())
            .map(|m| json!({"value": m["model"], "name": m["displayName"], "description": m["description"]}))
            .collect();
        if self.current().is_none() && !self.model.is_empty() {
            models.insert(0, json!({"value": self.model, "name": self.model}));
        }
        let mut options = vec![
            json!({"id": MODE, "name": "Approval Preset", "category": "mode", "type": "select",
                "currentValue": self.mode_id(), "options": presets}),
            json!({"id": MODEL, "name": "Model", "category": "model", "type": "select", "currentValue": self.model,
                "options": models}),
        ];
        let efforts = self.efforts();
        if efforts.len() > 1 {
            let default = self.current().and_then(|m| m["defaultReasoningEffort"].as_str()).unwrap_or("medium");
            let levels: Vec<Value> = efforts
                .iter()
                .map(|e| json!({"value": e["reasoningEffort"], "name": capitalized(e["reasoningEffort"].as_str().unwrap_or_default()),
                    "description": e["description"]}))
                .collect();
            options
                .push(json!({"id": EFFORT, "name": "Reasoning Effort", "category": "thought_level", "type": "select",
                "currentValue": self.effort.as_deref().unwrap_or(default), "options": levels}));
        }
        let speeds = self.speeds();
        if speeds.len() > 1 {
            let default = self.current().and_then(|m| m["defaultServiceTier"].as_str());
            let selected = self
                .speed
                .as_deref()
                .into_iter()
                .chain(self.inherited_speed.as_deref())
                .chain(default)
                .find(|id| speeds.iter().any(|c| c["value"] == *id))
                .unwrap_or("default");
            options.push(json!({"id": SPEED, "name":"Speed", "category":"model_config", "type":"select",
                "currentValue":selected, "options":speeds}));
        }
        options
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models() -> Vec<Value> {
        vec![json!({"id": "sol", "model": "gpt-6.1-sol", "displayName": "Sol", "description": "", "hidden": false,
            "defaultReasoningEffort": "medium", "supportedReasoningEfforts": [
                {"reasoningEffort": "low", "description": ""}, {"reasoningEffort": "medium", "description": ""},
                {"reasoningEffort": "high", "description": ""}]})]
    }

    #[test]
    fn speed_shows_the_thread_tier_without_overriding_it() {
        let mut list = models();
        list[0]["serviceTiers"] = json!([{"id":"priority","name":"Fast"}]);
        list[0]["defaultServiceTier"] = json!("default");
        let config = Config::new(&json!({"model":"sol","serviceTier":"priority"}), list);
        assert_eq!(config.options().last().unwrap()["currentValue"], "priority");
        assert!(config.speed.is_none());
    }

    #[test]
    fn speed_follows_the_models_tiers_independently_of_effort() {
        let mut list = models();
        list[0]["serviceTiers"] = json!([{"id":"priority","name":"Fast"},{"id":"future","name":"Ultra"}]);
        list[0]["defaultServiceTier"] = json!("priority");
        let mut config = Config::new(&json!({"model":"sol","reasoningEffort":"low"}), list);
        assert_eq!(config.options().last().unwrap()["currentValue"], "priority");
        assert!(config.takes_speed("future"));
        assert!(!config.takes_speed("unknown"));
        config.speed = Some("default".into());
        assert_eq!(config.options().last().unwrap()["currentValue"], "default");
        assert_eq!(config.effort.as_deref(), Some("low"));
        config.model = "other".into();
        assert!(!config.takes_speed("priority"));
        assert!(config.options().iter().all(|o| o["id"] != SPEED));
    }

    #[test]
    fn a_thread_opens_in_the_preset_codex_reports_with_codex_acps_ids() {
        let opened = |approval: &str, reviewer: &str, sandbox: &str| {
            json!({"model": "gpt-6.1-sol", "approvalPolicy": approval, "approvalsReviewer": reviewer,
                "sandbox": {"type": sandbox, "networkAccess": false}})
        };
        let id = |o: &Value| Config::new(o, models()).mode.map(|p| p.id);
        assert_eq!(id(&opened("on-request", "user", "readOnly")), Some("read-only"), "an untrusted folder");
        assert_eq!(id(&opened("on-request", "user", "workspaceWrite")), Some("workspace"), "Codex's Default");
        assert_eq!(id(&opened("on-request", "auto_review", "workspaceWrite")), Some("agent"));
        assert_eq!(id(&opened("never", "auto_review", "dangerFullAccess")), Some("agent-full-access"));
        let custom = Config::new(&opened("untrusted", "user", "workspaceWrite"), models());
        assert_eq!(custom.mode, None);
        let fields = custom.session_fields();
        assert_eq!(fields["modes"]["currentModeId"], CUSTOM, "never shown as a preset it isn't in");
        let modes = crate::modes::Modes::from_session(&fields, "codex").expect("modes");
        assert_eq!(modes.stand_in(crate::modes::AUTO).map(|m| m.id.as_str()), Some("agent"));
        let listed = Config::new(&opened("on-request", "user", "readOnly"), models()).session_fields();
        assert!(listed["modes"]["availableModes"].as_array().unwrap().iter().all(|m| m["id"] != CUSTOM));
    }

    #[test]
    fn switching_keeps_the_sandbox_codex_opened_with_where_it_is_the_same_kind() {
        let sandbox = json!({"type": "workspaceWrite", "writableRoots": ["/extra"], "networkAccess": true});
        let mut config = Config::new(
            &json!({"model": "m", "approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": sandbox}),
            models(),
        );
        assert_eq!(config.switch("agent").expect("a preset")["sandboxPolicy"], sandbox);
        assert_eq!(config.switch("read-only").expect("a preset")["sandboxPolicy"], json!({"type": "readOnly"}));
        assert_eq!(config.switch(CUSTOM), None, "it opened in a preset");
    }

    #[test]
    fn a_thread_that_opened_in_custom_can_go_back_to_it_after_a_preset() {
        let sandbox = json!({"type": "workspaceWrite", "writableRoots": ["/extra"]});
        let opened =
            json!({"model": "m", "approvalPolicy": "untrusted", "approvalsReviewer": "user", "sandbox": sandbox});
        let mut config = Config::new(&opened, models());
        let full = config.switch("agent-full-access").expect("a preset");
        assert_eq!(full["approvalPolicy"], "never");
        let fields = config.session_fields();
        assert_eq!(fields["modes"]["currentModeId"], "agent-full-access");
        let mut modes = crate::modes::Modes::from_session(&fields, "codex").expect("modes");
        modes.opening = Some(CUSTOM.to_owned());
        let back = crate::modes::switch(Some(&modes), Some(crate::modes::ASK));
        assert!(matches!(back, crate::modes::Switch::To(m) if m.id == CUSTOM), "Ask me goes back to it: {back:?}");
        assert_eq!(
            config.switch(CUSTOM),
            Some(json!({"approvalPolicy": "untrusted", "approvalsReviewer": "user", "sandboxPolicy": sandbox}))
        );
        assert_eq!(config.session_fields()["modes"]["currentModeId"], CUSTOM);
    }

    #[test]
    fn a_missing_catalog_still_knows_the_opened_model_only() {
        let config = Config::new(&json!({"model":"gpt"}), vec![]);
        assert_eq!(config.knows("gpt").as_deref(), Some("gpt"));
        assert_eq!(config.knows("missing"), None);
        assert_eq!(Config::new(&json!({}), models()).knows("missing"), None);
    }

    #[test]
    fn effort_is_offered_for_a_model_with_several() {
        let config = Config::new(&json!({"model": "gpt-6.1-sol", "sandbox": {}}), models());
        let options = config.options();
        let effort = options.iter().find(|o| o["id"] == EFFORT).expect("effort");
        assert_eq!(effort["currentValue"], "medium");
        assert!(config.takes_effort("high") && !config.takes_effort("xhigh"));
        assert_eq!(config.knows("sol").as_deref(), Some("gpt-6.1-sol"));
    }
}
