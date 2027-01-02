//! Memory's events, never a memory's or an error's text: `dream_failed`, a dreaming run that failed
//! (`chat::memory::dream`, #772); `dream_ran`, every run that ended; `memory_tool`, a bot's call of a memory tool;
//! `memory_edited` and `memory_imported`, the user's own changes on an app's memory screen.

use super::{Event, capture};
use crate::hub::Hub;
use serde_json::{Value, json};

/// A dreaming run failed on the bot's `agent`: why (`dream_failure::why_failed`), and how many runs in a row have.
pub fn dream_failed(hub: &Hub, agent: &str, error: &anyhow::Error, failures: u32) {
    let mut p = json!({"agent": agent, "failures": failures});
    super::dream_failure::why_failed(&mut p, error);
    capture(hub, Event::DreamFailed, p.as_object().cloned().unwrap_or_default());
}

/// Why a run or a tool call failed, as `turn_finished`'s category.
pub fn failure(error: &anyhow::Error) -> &'static str {
    super::turns::failure_kind(error).0
}

/// A dreaming run ended: `properties` says how, as `chat::memory::dream::run` filled it.
pub fn dream_ran(hub: &Hub, properties: &Value) {
    capture(hub, Event::DreamRan, properties.as_object().cloned().unwrap_or_default());
}

/// A bot called a memory tool: `properties` says which and how (`chat::memory::tools`); `result` whether it went
/// through, and why not.
pub fn memory_tool(hub: &Hub, properties: &mut Value, result: Result<(), &anyhow::Error>) {
    properties["outcome"] = if result.is_ok() { "ok" } else { "failed" }.into();
    if let Err(error) = result {
        properties["reason"] = refusal(error).into();
    }
    capture(hub, Event::MemoryTool, properties.as_object().cloned().unwrap_or_default());
}

/// The user changed memory on an app's memory screen: `properties` says what and how it went (`chat::memory::edit_api`).
pub fn memory_edited(hub: &Hub, properties: &Value) {
    capture(hub, Event::MemoryEdited, properties.as_object().cloned().unwrap_or_default());
}

/// The user imported Claude Code's own memory: `properties` counts what came in and why the rest didn't.
pub fn memory_imported(hub: &Hub, properties: &Value) {
    capture(hub, Event::MemoryImported, properties.as_object().cloned().unwrap_or_default());
}

/// A memory tool's refusal as a category: a check's own code, else the shape of the host's message.
pub fn refusal(error: &anyhow::Error) -> &'static str {
    // A check's refusal comes as is, or wrapped in the store's error (`Store::memory_read`), whose source it isn't.
    let code = error.chain().find_map(|c| match c.downcast_ref::<codync_mem::store::Error>() {
        Some(codync_mem::store::Error::Refused(refusal)) => Some(refusal.code()),
        _ => c.downcast_ref::<codync_mem::check::Refusal>().map(|r| r.code()),
    });
    if let Some(code) = code {
        return code;
    }
    let text = format!("{error:#}");
    // ponytail: message shapes from `chat::memory`; give those errors a type if this list grows.
    [
        ("plan thread", "plan_thread"),
        ("Read it again", "stale_old"),
        ("more than once", "ambiguous_old"),
        ("There's no", "no_file"),
        ("doesn't use the shared", "shared_off"),
        (crate::chat::memory::MEMORY_OFF, "memory_off"),
        ("required", "missing_argument"),
        ("Give append", "missing_argument"),
        ("changed since", "conflict"),
        // `search_history` from an id that isn't in the chats it reads; a thread's own were refused so before 2.65.0.
        ("no message ", "unknown_message"),
        (crate::chat::memory::section::UNAVAILABLE, "section_unavailable"),
    ]
    .into_iter()
    .find_map(|(shape, code)| text.contains(shape).then_some(code))
    .unwrap_or_else(|| failure(error))
}

#[cfg(test)]
mod tests {
    use super::refusal;
    use codync_mem::{check::Refusal, store};

    #[test]
    fn a_refusal_is_its_check_code_wrapped_or_not_else_the_message_shape() {
        let stale = anyhow::anyhow!(crate::chat::memory::section::UNAVAILABLE);
        assert_eq!(refusal(&stale), "section_unavailable");
        let wrapped = anyhow::Error::from(store::Error::from(Refusal::NotAsked)).context("edit_memory");
        assert_eq!(refusal(&wrapped), "not_asked");
        assert_eq!(refusal(&anyhow::Error::from(Refusal::NotAsked)), "not_asked");
        assert_eq!(refusal(&anyhow::anyhow!("old isn't in notes.md. Read it again.")), "stale_old");
        assert_eq!(refusal(&anyhow::anyhow!("{}", crate::chat::memory::MEMORY_OFF)), "memory_off");
        assert_eq!(refusal(&anyhow::anyhow!("no message e5 there")), "unknown_message");
    }
}
