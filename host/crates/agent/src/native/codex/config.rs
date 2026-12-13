//! A Codex session's modes and config options in ACP's terms: the approval presets codex-acp offered (ids kept, so a
//! bot's saved mode still names one), the models `model/list` gives, and the model's reasoning effort.

use serde_json::{Value, json};

pub const MODE: &str = "mode";
pub const MODEL: &str = "model";
pub const EFFORT: &str = "reasoning_effort";

/// One approval preset: how Codex asks, who reviews what it asks, and its sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    name: &'static str,
    description: &'static str,
    /// `approvalPolicy`.
    pub approval: &'static str,
    /// `approvalsReviewer`.
    pub reviewer: &'static str,
    /// `sandbox` on `thread/start`.
    pub sandbox: &'static str,
}

pub const PRESETS: [Preset; 3] = [
    Preset {
        id: "read-only",
        name: "Read-only",
        description: "Codex can read files in the workspace; editing or going online asks first",
        approval: "on-request",
        reviewer: "user",
        sandbox: "read-only",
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
        reviewer: "user",
        sandbox: "danger-full-access",
    },
];

impl Preset {
    pub fn by_id(id: &str) -> Option<Self> {
        PRESETS.into_iter().find(|p| p.id == id)
    }

    /// The preset a thread runs in, from its `sandbox` policy as Codex reports it.
    pub fn of_sandbox(policy: &Value) -> Self {
        match policy["type"].as_str() {
            Some("readOnly") => PRESETS[0],
            Some("dangerFullAccess") => PRESETS[2],
            _ => PRESETS[1],
        }
    }

    /// `turn/start`'s `sandboxPolicy` for it: none of Codex's own inside the app's sandbox (Seatbelt can't nest).
    pub fn sandbox_policy(self) -> Value {
        if crate::footprint::outer_sandbox() {
            return json!({"type": "dangerFullAccess"});
        }
        match self.sandbox {
            "read-only" => json!({"type": "readOnly"}),
            "danger-full-access" => json!({"type": "dangerFullAccess"}),
            _ => json!({"type": "workspaceWrite"}),
        }
    }
}

/// What a session runs with now.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// `model/list`'s models.
    models: Vec<Value>,
    pub model: String,
    pub effort: Option<String>,
    pub mode: Preset,
}

impl Config {
    /// From the answer that opened the thread and the model list.
    pub fn new(opened: &Value, models: Vec<Value>) -> Self {
        Self {
            models,
            model: opened["model"].as_str().unwrap_or_default().to_owned(),
            effort: opened["reasoningEffort"].as_str().map(str::to_owned),
            mode: Preset::of_sandbox(&opened["sandbox"]),
        }
    }

    fn current(&self) -> Option<&Value> {
        self.models.iter().find(|m| m["model"] == self.model.as_str() || m["id"] == self.model.as_str())
    }

    /// The model `id` names, by its id or model name.
    pub fn knows(&self, id: &str) -> Option<String> {
        let model = self.models.iter().find(|m| m["id"] == id || m["model"] == id)?;
        model["model"].as_str().map(str::to_owned)
    }

    fn efforts(&self) -> Vec<&Value> {
        self.current().and_then(|m| m["supportedReasoningEfforts"].as_array()).into_iter().flatten().collect()
    }

    pub fn takes_effort(&self, effort: &str) -> bool {
        self.efforts().iter().any(|e| e["reasoningEffort"] == effort)
    }

    /// The `modes` and `configOptions` a session's answer carries.
    pub fn session_fields(&self) -> Value {
        let modes: Vec<Value> =
            PRESETS.iter().map(|p| json!({"id": p.id, "name": p.name, "description": p.description})).collect();
        json!({
            "modes": {"currentModeId": self.mode.id, "availableModes": modes},
            "configOptions": self.options(),
        })
    }

    /// ACP's `configOptions`: the preset, the model, and its reasoning effort where it has more than one.
    pub fn options(&self) -> Vec<Value> {
        let presets: Vec<Value> =
            PRESETS.iter().map(|p| json!({"value": p.id, "name": p.name, "description": p.description})).collect();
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
                "currentValue": self.mode.id, "options": presets}),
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
    fn a_thread_opens_in_the_preset_its_sandbox_says_with_codex_acps_ids() {
        let opened = json!({"model": "gpt-6.1-sol", "sandbox": {"type": "readOnly"}});
        let config = Config::new(&opened, models());
        assert_eq!(config.mode.id, "read-only");
        let modes = crate::modes::Modes::from_session(&config.session_fields(), "codex").expect("modes");
        assert_eq!(modes.stand_in(crate::modes::AUTO).map(|m| m.id.as_str()), Some("agent"));
        assert_eq!(Preset::of_sandbox(&json!({"type": "workspaceWrite"})).id, "agent");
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
