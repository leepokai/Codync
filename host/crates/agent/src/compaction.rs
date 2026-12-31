//! How an agent summarizes its session when its app asks: ACP has no method for it (only the `usage_update` and
//! `compaction_update` notifications), so an agent that can lists a `/` command (`available_commands_update`), and a
//! prompt of that command runs it.

use serde_json::Value;
use std::time::Duration;

/// The names agents list the command under, by preference: `compact` (OpenCode, pi, oh-my-pi, Copilot CLI, Mistral
/// Vibe, Goose, `CodeBuddy`, Grok Build), then `compress` (Qwen Code, Hermes), then `summarize`. Gemini CLI's `/compress`
/// works only in its terminal: over ACP it isn't listed, and the model would get it as plain text.
const NAMES: [&str; 3] = ["compact", "compress", "summarize"];

/// Agents that run a compaction command they leave out of their list: Kilo handles `/compact` (checked on 7.8.32).
const UNLISTED: [(&str, &str); 1] = [("kilo", "compact")];

/// Agents whose answer alone cannot confirm success: Kimi Code 2.11 may answer early, 2.12 also settles on cancellation
/// (docs/upstream-agents/kimi-code.md). [`Acp`](crate::acp::Acp) hands their answer on once they said that they are done,
/// as far as it knows their words.
const ANSWERS_EARLY: [&str; 1] = ["kimi"];

/// How long an agent that compacts may say nothing of it: longer than any summary takes, so one whose end it never tells
/// holds no chat for good.
pub const LONGEST: Duration = Duration::from_mins(10);

/// The prompt that makes `agent` (its id) compact its session, from the names of the commands it lists (with or
/// without the leading `/`); none when it has none of them.
pub fn command<'a>(agent: &str, listed: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let listed: Vec<&str> = listed.into_iter().map(|n| n.trim().trim_start_matches('/')).collect();
    NAMES
        .into_iter()
        .find(|name| listed.contains(name))
        .or_else(|| UNLISTED.iter().find(|(id, _)| *id == agent).map(|&(_, name)| name))
        .map(|name| format!("/{name}"))
}

/// Whether `prompt` runs a compaction, alone or with what its summary should keep, in an agent that has the command as
/// `/compact`.
pub(crate) fn asked(prompt: &Value) -> bool {
    prompt[0]["text"].as_str().is_some_and(|text| text.split_whitespace().next() == Some("/compact"))
}

/// Whether `agent` has compacted by the time it answers the prompt of [`command`], and so takes the next one. From any
/// other, only a `compaction_update` says that it has.
pub fn done_when_answered(agent: &str) -> bool {
    !ANSWERS_EARLY.contains(&agent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_command_itself_compacts() {
        let says = |text: &str| asked(&json!([{"type": "text", "text": text}]));
        assert!(says("/compact") && says("/compact keep every path"));
        assert!(!says("/compacted") && !says("run /compact"));
        assert!(!asked(&json!([])));
    }

    #[test]
    fn the_agents_own_name_for_compaction_is_found() {
        assert_eq!(command("qwen-code", ["model", "compress", "summarize"]).as_deref(), Some("/compress"));
        assert_eq!(command("opencode", ["/compact", "summarize"]).as_deref(), Some("/compact"), "the usual name first");
        assert_eq!(command("kilo", ["model"]).as_deref(), Some("/compact"), "runs it without listing it");
        assert_eq!(command("gemini", ["about", "init"]), None, "an agent that can't compact on request");
    }
}
