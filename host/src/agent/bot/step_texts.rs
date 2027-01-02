//! What a step was asked and returned, whole. Its entry, which every app is sent, keeps the start of each; a test's
//! verdict or an error stands at the end of what a command printed. So once a step has ended, what its entry has no room
//! for goes beside it (`store::step_texts`), on this computer alone.

use super::Actor;
use super::own_tool;
use super::tool_entry::{STEP_TEXT, calls, output};
use super::tool_input;
use super::turn::tool_open;
use crate::analytics::errors::host_error;
use crate::mcp::BUILTIN_SERVERS;
use crate::store::{Entry, StepPart, StepText, Store};
use anyhow::Result;
use codync_agent::events::ToolContent;
use codync_agent::mcp_names::Renamed;
use codync_mem::secrets;
use serde_json::Value;
use std::borrow::Cow;

/// The most of one text that is kept, in bytes: past it, its start and its end.
const MOST: usize = 100_000;
/// How far past a cut a secret is looked for, so the cut keeps no half of a key block: none is longer.
const KEY_BLOCK: usize = 16 * 1024;
/// Codync's servers whose tools act on something outside it. The rest tell or change what Codync keeps, or work on
/// another computer.
const OUTSIDE: [&str; 3] = ["computer", "browser", "composio"];

/// A running call's texts as last heard: each update brings the whole output so far.
#[derive(Default)]
pub(super) struct Heard {
    input: Option<Value>,
    output: Option<String>,
}

impl Actor {
    /// Hears what an update of call `id` brings, whole.
    pub(super) fn hear_texts(&mut self, id: &str, input: Option<Value>, content: Option<&[ToolContent]>) {
        let output = content.map(output).filter(|output| !output.is_empty());
        if input.is_none() && output.is_none() {
            return;
        }
        let heard = self.step_texts.entry(id.to_owned()).or_default();
        heard.input = input.or(heard.input.take());
        heard.output = output.or(heard.output.take());
    }

    /// Once call `id` has ended, as its entry `step` says, keeps what was heard of it that isn't there. An update after
    /// the end (work in the background) replaces what the one before it kept.
    pub(super) fn keep_texts(&mut self, id: &str, step: &Entry) {
        if !tool_open(&step.data)
            && let Some(heard) = self.step_texts.remove(id)
        {
            self.keep_heard(&heard, step);
        }
    }

    /// The steps still running are cut off, with the turn or the host: keeps what was heard of each so far.
    pub(super) fn keep_cut_texts(&mut self) {
        for (id, heard) in std::mem::take(&mut self.step_texts) {
            if let Some(step) = self.tools.get(&id).and_then(|entry| self.hub.store.entry(entry)) {
                self.keep_heard(&heard, &step);
            }
        }
    }

    fn keep_heard(&self, heard: &Heard, step: &Entry) {
        // No agent can look up a workflow's log later.
        if self.lane.workflow_log() || copies(&step.data) || script_copies(heard, &step.data, self.renamed()) {
            return;
        }
        if let Err(error) = keep(&self.hub.store, heard, step) {
            host_error!(&self.hub, "couldn't keep a step's whole text", error: &error, bot = %self.cfg.id);
        }
    }
}

/// Keeps what was `heard` of a call beside its entry `step`, as far as that has no room for it.
fn keep(store: &Store, heard: &Heard, step: &Entry) -> Result<()> {
    if let Some(input) = heard.input.as_ref().and_then(|input| arguments(input, &step.data)) {
        store.set_step_text(step.seq, StepPart::Input, Some(&input))?;
    }
    if let Some(output) = &heard.output {
        let whole = (output.len() > STEP_TEXT).then(|| within(output));
        store.set_step_text(step.seq, StepPart::Output, whole.as_ref())?;
    }
    Ok(())
}

/// Whether what step `data` returned is a copy of what Codync keeps elsewhere (a chat, memory, a task) or was read on
/// another computer. Kept whole, the copy would outlive what is deleted there, or the right to read it: an agent that
/// needs it asks again.
fn copies(data: &Value) -> bool {
    let tool = &data["tool"];
    // An outside server's tool is drawn `mcp`. So is one of `remote`'s, which has no symbol of its own.
    let own = tool.is_object() && (tool["icon"] != "mcp" || tool["server"] == "remote");
    own && !OUTSIDE.iter().any(|server| tool["server"] == *server) && !calls(data, "chat", Some("dev_server_logs"))
}

/// [`copies`] for a script that calls tools (OpenCode's Code Mode), which has a label only when it makes one call of
/// Codync's. One whose code this host never heard may have called any.
fn script_copies(heard: &Heard, data: &Value, renamed: &Renamed) -> bool {
    if data["tool"].is_object() {
        return false;
    }
    let Some(input) = &heard.input else { return data["input"]["code"].is_string() };
    let Some(code) = input["code"].as_str() else { return false };
    BUILTIN_SERVERS.iter().any(|server| !OUTSIDE.contains(server) && own_tool::names(code, server, renamed))
}

/// A call's whole arguments, when its entry has only the start of some and nothing else has the rest: a file's change is
/// in the file, and a command is mostly its step's title.
fn arguments(input: &Value, data: &Value) -> Option<StepText> {
    if data["toolKind"] == "edit" {
        return None;
    }
    let mut whole = tool_input::whole(input).0.filter(|whole| *whole != data["input"])?;
    let title = data["title"].as_str().unwrap_or_default();
    if whole["command"].as_str().is_some_and(|command| title.contains(command)) {
        return None;
    }
    hide_secrets(&mut whole);
    Some(StepText { text: whole.to_string(), left_out: 0 })
}

fn hide_secrets(value: &mut Value) {
    match value {
        Value::String(text) => {
            if let Cow::Owned(masked) = secrets::mask(text) {
                *text = masked;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(hide_secrets),
        Value::Object(map) => map.values_mut().for_each(hide_secrets),
        _ => {}
    }
}

/// `text` as it is kept: no line with a secret, and past [`MOST`] its start and its end, half each.
fn within(text: &str) -> StepText {
    if text.len() <= MOST {
        return StepText { text: secrets::mask(text).into_owned(), left_out: 0 };
    }
    let half = MOST / 2;
    let start = secrets::mask(&text[..text.floor_char_boundary(half + KEY_BLOCK)]);
    let end = secrets::mask(&text[text.ceil_char_boundary(text.len() - half - KEY_BLOCK)..]);
    let start = &start[..start.floor_char_boundary(half)];
    let end = &end[end.ceil_char_boundary(end.len().saturating_sub(half))..];
    let left_out = text.len() - start.len() - end.len();
    StepText { text: format!("{start}\n… {left_out} bytes weren't kept …\n{end}"), left_out }
}

#[cfg(test)]
mod tests;
