//! A Codex session's modes and config options in ACP's terms: Codex's approval presets (codex-acp's ids kept, so a
//! bot's saved mode still names one), the models `model/list` gives, and the model's reasoning effort. A thread opens
//! in whatever Codex's own config gives it; one that matches no preset lists as [`CUSTOM`].

use serde_json::{Value, json};

pub const MODE: &str = "mode";
pub const MODEL: &str = "model";
pub const EFFORT: &str = "reasoning_effort";

/// The mode a thread is in when Codex's config opened it in no preset (another approval policy, say): listed only then,
/// so the session shows the mode it really runs in. It can't be picked back once left.
pub const CUSTOM: &str = "custom";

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

pub const PRESETS: [Preset; 4] = [
    Preset {
        id: "read-only",
        name: "Read-only",
        description: "Codex can read files in the workspace; editing or going online asks first",
        approval: "on-request",
        reviewer: "user",
        sandbox: "read-only",
    },
    Preset {
        id: "workspace",
        name: "Default",
        description: "Codex edits files in the workspace and runs commands; going online or editing other files asks first",
        approval: "on-request",
        reviewer: "user",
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
        reviewer: "user",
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

    /// The `type` of its `sandboxPolicy`.
    fn policy_type(self) -> &'static str {
        match self.sandbox {
            "read-only" => "readOnly",
            "danger-full-access" => "dangerFullAccess",
            _ => "workspaceWrite",
        }
    }

    /// `turn/start`'s `sandboxPolicy` for it: the one the thread `opened` with where it is of the same type, so the
    /// writable folders and network access Codex's config gave it stay.
    pub fn sandbox_policy(self, opened: &Value) -> Value {
        if opened["type"] == self.policy_type() { opened.clone() } else { json!({"type": self.policy_type()}) }
    }
}

/// What a session runs with now.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// `model/list`'s models.
    models: Vec<Value>,
    pub model: String,
    pub effort: Option<String>,
    /// `None`: the thread is still in the [`CUSTOM`] mode it opened in.
    pub mode: Option<Preset>,
    /// The sandbox policy the thread opened with.
    pub opened_sandbox: Value,
}

impl Config {
    /// From the answer that opened the thread and the model list.
    pub fn new(opened: &Value, models: Vec<Value>) -> Self {
        Self {
            models,
            model: opened["model"].as_str().unwrap_or_default().to_owned(),
            effort: opened["reasoningEffort"].as_str().map(str::to_owned),
            mode: Preset::of(opened),
            opened_sandbox: opened["sandbox"].clone(),
        }
    }

    /// The modes it lists: Codex's presets, and [`CUSTOM`] while the thread is still in it.
    fn modes(&self) -> Vec<Value> {
        let mut modes: Vec<Value> =
            PRESETS.iter().map(|p| json!({"id": p.id, "name": p.name, "description": p.description})).collect();
        if self.mode.is_none() {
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
        json!({
            "modes": {"currentModeId": self.mode_id(), "availableModes": self.modes()},
            "configOptions": self.options(),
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
        let opened = json!({"type": "workspaceWrite", "writableRoots": ["/extra"], "networkAccess": true});
        assert_eq!(Preset::by_id("agent").unwrap().sandbox_policy(&opened), opened);
        assert_eq!(Preset::by_id("read-only").unwrap().sandbox_policy(&opened), json!({"type": "readOnly"}));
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
