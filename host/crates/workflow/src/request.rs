//! A script can describe an agent but cannot select credentials or grant permissions.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
pub const ALIASES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Harness {
    pub id: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Request {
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
    pub fn check(&self, known: fn(&str) -> bool) -> Result<()> {
        ensure!(
            word(&self.id) && self.model.as_deref().is_none_or(word) && self.effort.as_deref().is_none_or(word),
            "invalid workflow agent setting"
        );
        ensure!(self.id == "custom" || known(&self.id), "unknown workflow harness");
        Ok(())
    }
}

impl Request {
    pub fn check(&self, known: fn(&str) -> bool) -> Result<()> {
        ensure!(self.bot.as_deref() != Some(""), "Choose a bot for this step");
        self.check_draft(known)
    }

    // Unassigned canvas steps can be saved, but cannot run.
    pub(crate) fn check_draft(&self, known: fn(&str) -> bool) -> Result<()> {
        if self.agent_type.is_some() || !self.disallowed_tools.is_empty() {
            ensure!(self.bot.is_none(), "agent types and tool restrictions require a one-off agent");
            check_agent(self)?;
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
            harness.check(known)?;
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

fn valid_name(name: &str) -> bool {
    name.len() <= 80
        && name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn check_agent(r: &Request) -> Result<()> {
    ensure!(r.agent_type.as_deref().is_none_or(valid_name), "invalid workflow agent name");
    check_tools(&r.disallowed_tools)
}

pub fn check_tools(names: &[String]) -> Result<()> {
    ensure!(names.len() <= 64 && names.iter().all(|s| valid_name(s)), "use plain workflow tool names");
    Ok(())
}
