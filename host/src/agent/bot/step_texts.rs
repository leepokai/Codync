//! What a step was asked and returned, whole. Its entry, which every app is sent, keeps the start of each; a test's
//! verdict or an error stands at the end of what a command printed. So once a step has ended, what its entry has no room
//! for goes beside it (`store::step_texts`), on this computer alone.

use super::Actor;
use super::own_tool::{self, Call, Spelling};
use super::tool_entry::{STEP_TEXT, calls, output};
use super::tool_input;
use super::turn::tool_open;
use crate::analytics::errors::host_error;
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

/// A call's texts as last heard: each update brings the whole output so far.
#[derive(Default)]
pub(super) struct Heard {
    input: Option<Value>,
    output: Option<String>,
}

impl Actor {
    /// Hears what an update of call `id` brings, whole, and once the call has ended, as its entry `step` says, keeps what
    /// was heard of it that isn't there. Its arguments are kept as they come: an agent says them once, and the host may
    /// stop before the call ends. An update after the end (work in the background) replaces what the one before it kept.
    pub(super) fn keep_texts(&mut self, id: &str, input: Option<Value>, content: Option<&[ToolContent]>, step: &Entry) {
        let mut heard = self.step_texts.remove(id).unwrap_or_else(|| self.heard_before(step));
        let open = tool_open(&step.data);
        // Some agents say them again with each piece of output.
        let said = Heard { input: input.filter(|input| heard.input.as_ref() != Some(input)), output: None };
        if open && said.input.is_some() {
            self.keep_heard(&said, step);
        }
        heard.input = said.input.or(heard.input);
        heard.output = content.map(output).filter(|output| !output.is_empty()).or(heard.output);
        if open {
            self.step_texts.insert(id.to_owned(), heard);
        } else {
            self.keep_heard(&heard, step);
        }
    }

    /// The arguments kept of a step this host hears of for the first time: the host before it heard them.
    fn heard_before(&self, step: &Entry) -> Heard {
        let input = self.hub.store.step_text(step.seq, StepPart::Input).and_then(|kept| {
            serde_json::from_str(&kept.text)
                .inspect_err(|error| tracing::warn!(error = format!("{error:#}"), "couldn't read a step's arguments"))
                .ok()
        });
        Heard { input, output: None }
    }

    /// The steps still running are cut off, or go on with the next host: keeps what was heard of each so far.
    pub(super) fn keep_cut_texts(&mut self) {
        for (id, heard) in std::mem::take(&mut self.step_texts) {
            if let Some(step) = self.tools.get(&id).and_then(|entry| self.hub.store.entry(entry)) {
                self.keep_heard(&heard, &step);
            }
        }
    }

    fn keep_heard(&self, heard: &Heard, step: &Entry) {
        // No agent can look up a workflow's log later.
        if self.lane.workflow_log() {
            return;
        }
        let store = &self.hub.store;
        let copies = copies(heard, &step.data, Spelling::of(&self.cfg.backend), self.renamed());
        // An update can say only now whose tool it is.
        let kept = if copies { store.drop_step_texts(step.seq) } else { keep(store, heard, step) };
        if let Err(error) = kept {
            host_error!(&self.hub, "couldn't keep a step's whole text", error: &error, bot = %self.cfg.id);
        }
    }
}

/// Keeps what was `heard` of a call beside its entry `step`, as far as that has no room for it.
fn keep(store: &Store, heard: &Heard, step: &Entry) -> Result<()> {
    if let Some(input) = &heard.input {
        store.set_step_text(step.seq, StepPart::Input, arguments(input, &step.data).as_ref())?;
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
fn copies(heard: &Heard, data: &Value, spelling: Option<Spelling>, renamed: &Renamed) -> bool {
    let tool = &data["tool"];
    // An outside server's tool is drawn `mcp`. So is one of `remote`'s, which has no symbol of its own.
    if tool.is_object() && (tool["icon"] != "mcp" || tool["server"] == "remote") {
        let outside =
            OUTSIDE.iter().any(|server| calls(data, server, None)) || calls(data, "chat", Some("dev_server_logs"));
        return !outside;
    }
    let text = |key: &str| data[key].as_str().unwrap_or_default();
    let input = heard.input.as_ref().unwrap_or(&data["input"]);
    // Whatever its kind: an agent may call a shell on another computer a command, whose title no label is read from.
    let call = Call { title: text("title"), kind: None, id: text("toolCallId"), input };
    if let Some(server) = spelling.and_then(|spelling| spelling.server(&call, renamed)) {
        return !OUTSIDE.contains(&server);
    }
    !tool.is_object() && may_copy(heard, &call, renamed)
}

/// [`copies`] for a call read as no server's: a script that calls tools (OpenCode's Code Mode), or one named in a way no
/// agent wrote before.
fn may_copy(heard: &Heard, call: &Call, renamed: &Renamed) -> bool {
    let code = call.input["code"].as_str().unwrap_or_default();
    // Its entry has only the start of a script, and no host kept it whole: the rest may call any.
    let cut = heard.input.is_none() && code.ends_with('…');
    // A command can mention a tool anywhere; what calls one is titled by its name.
    let name = call.title.split_whitespace().next().unwrap_or_default();
    let mut named = own_tool::named(name, renamed).chain(own_tool::named(code, renamed));
    cut || named.any(|server| !OUTSIDE.contains(&server))
}

/// A call's whole arguments, when its entry has only the start of some and nothing else has the rest: a file's change is
/// in the file, and a command is mostly its step's title.
fn arguments(input: &Value, data: &Value) -> Option<StepText> {
    if data["toolKind"] == "edit" {
        return None;
    }
    let whole = tool_input::whole(input).0.filter(|whole| *whole != data["input"])?;
    let title = data["title"].as_str().unwrap_or_default();
    if whole["command"].as_str().is_some_and(|command| title.contains(command)) {
        return None;
    }
    // First: arguments too long for a card are cut, and half a secret is none any rule knows.
    let mut hidden = input.clone();
    hide_secrets(&mut hidden);
    Some(StepText { text: tool_input::whole(&hidden).0?.to_string(), left_out: 0 })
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
        let hidden = secrets::mask(text);
        if hidden.len() <= MOST {
            return StepText { text: hidden.into_owned(), left_out: 0 };
        }
        let (start, end) = hidden.split_at(hidden.floor_char_boundary(MOST / 2));
        return ends(start, 0, end);
    }
    let cut = text.floor_char_boundary(MOST / 2)..text.ceil_char_boundary(text.len() - MOST / 2);
    let from = text.ceil_char_boundary(cut.end - KEY_BLOCK);
    let [start, end] = secrets::mask_parts([
        (&text[..text.floor_char_boundary(cut.start + KEY_BLOCK)], 0..cut.start),
        (&text[from..], cut.end - from..text.len() - from),
    ]);
    ends(&start, cut.len(), &end)
}

/// A long text's `start` and `end`, its secrets hidden and `between` bytes of its middle left out already. Each is held
/// to half of [`MOST`] here: what hides a line is longer than a short password is.
fn ends(start: &str, between: usize, end: &str) -> StepText {
    let first = &start[..start.floor_char_boundary(MOST / 2)];
    let last = &end[end.ceil_char_boundary(end.len().saturating_sub(MOST / 2))..];
    let left_out = between + start.len() - first.len() + end.len() - last.len();
    StepText { text: format!("{first}\n… {left_out} bytes weren't kept …\n{last}"), left_out }
}

#[cfg(all(test, unix))]
mod tests;
