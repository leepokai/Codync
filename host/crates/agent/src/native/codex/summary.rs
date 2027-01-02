//! What Codex is asked for when it summarizes a thread itself, as it does for every provider but `OpenAI` and Azure,
//! whose servers compact it and take no prompt. Its config's `compact_prompt` stands in for the whole of Codex's
//! prompt, so what a client wants a summary to keep goes after one that asks for a summary.

use crate::acp::Acp;
use serde_json::{Value, json};

const PROMPT: &str = "compact_prompt";

/// The prompt where the user has none of their own. Codex never tells the one it would use.
// interface-text-ok: only the model reads it
const TASK: &str = "Write a handoff summary of this conversation for the agent that goes on with the work. It sees only \
                    your summary, not the conversation. Say what is done, what was decided and why, which limits and \
                    wishes of the user still hold, and what is left, with the next step. Add any facts, examples or \
                    references it needs. Keep it short and in order. Reply with the summary only, and don't go on with \
                    the work.";

/// What a session request's `_meta` adds to say what a summary of the conversation `keeps`.
pub fn meta(keeps: &str) -> Value {
    json!({"codync": {"summaryKeeps": keeps}})
}

/// Puts what the client wants a summary to keep (`params`, its session request) in a thread's `config`, after the prompt
/// that asks for one: the user's own, else [`TASK`]. A Codex that doesn't tell its config is left with the prompt it
/// has, which may be the user's.
pub(super) async fn ask_for(codex: &Acp, params: &Value, config: &mut Value) {
    let Some(keeps) = params["_meta"]["codync"]["summaryKeeps"].as_str() else { return };
    let set = match codex.request("config/read", json!({"cwd": params["cwd"]})).await {
        Ok(answer) => answer,
        Err(e) => {
            tracing::warn!(target: "agent", error = format!("{e:#}"), "reading the summary prompt in Codex's config");
            return;
        }
    };
    let prompt = own(config, &set["config"]).await.unwrap_or_else(|| TASK.to_owned());
    config[PROMPT] = format!("{prompt}\n\n{keeps}").into();
}

/// The user's own prompt, found as Codex finds it: `compact_prompt`, else what `experimental_compact_prompt_file` holds,
/// each in the overrides the client passes on (`config`) before their files (`set`).
async fn own(config: &Value, set: &Value) -> Option<String> {
    let text = |key: &str| {
        let value = if config[key].is_null() { &set[key] } else { &config[key] };
        value.as_str().map(str::trim).filter(|text| !text.is_empty())
    };
    if let Some(prompt) = text(PROMPT) {
        return Some(prompt.to_owned());
    }
    // One that can't be read, or is empty, has Codex refuse the thread and say why.
    let file = tokio::fs::read_to_string(text("experimental_compact_prompt_file")?).await.ok()?;
    Some(file.trim().to_owned()).filter(|prompt| !prompt.is_empty())
}
