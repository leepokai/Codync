//! Advances one JavaScript realm from caller-supplied replies. This module is not a sandbox.
//! Run untrusted input only in an isolated child with external time and memory limits.
//! The caller must authorize each returned action before executing it.
mod messages;
use crate::limits::{
    MAX_ERROR_CHARS, MAX_PARALLEL, MAX_SCRIPT_CALLS, MAX_TEXT, SCRIPT_JSON_DEPTH, SCRIPT_RECURSION_LIMIT,
    SCRIPT_STACK_LIMIT,
};
use crate::script::validator;
use anyhow::{Result, bail};
use boa_engine::builtins::promise::PromiseState;
use boa_engine::object::builtins::JsPromise;
use boa_engine::property::Attribute;
use boa_engine::vm::RuntimeLimits;
use boa_engine::{Context, JsError, JsResult, JsValue, NativeFunction, Source, js_string};
pub use messages::{WorkerCall, WorkerFresh, WorkerNote, WorkerReply, WorkerRequest};
use messages::{WorkerFresh as Fresh, WorkerNote as Note};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

struct Pending {
    pair: boa_engine::builtins::promise::ResolvingFunctions,
    optional: bool,
    timer: bool,
}

#[derive(Default)]
struct Host {
    active: bool,
    total: Option<i64>,
    spent: i64,
    index: i64,
    cancelled: Vec<i64>,
    pending: HashMap<i64, Pending>,
    fresh: Vec<Fresh>,
    notes: Vec<Note>,
    fatal: Option<String>,
    phase: Option<String>,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::default());
}

pub const DRIFT: &str = "This script didn't repeat itself";
pub struct Engine {
    context: Context,
    result: Option<JsPromise>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Promise resolvers are Boa GC roots. Release them before the realm
        // and its thread-local collector, including on replay drift.
        HOST.with(|host| *host.borrow_mut() = Host::default());
    }
}

impl Engine {
    /// One live engine per thread. Promise resolvers belong to the current thread's realm.
    pub fn start(script: &str, payload: &str, total: Option<i64>) -> Result<Self> {
        anyhow::ensure!(!HOST.with(|host| host.borrow().active), "a workflow engine is already active on this thread");
        let mut context = Context::builder().build().map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut limits = RuntimeLimits::default();

        limits.set_recursion_limit(SCRIPT_RECURSION_LIMIT);
        limits.set_stack_size_limit(SCRIPT_STACK_LIMIT);
        context.set_runtime_limits(limits);
        seal(&mut context)?;
        register(&mut context, total)?;
        let args = if payload.is_empty() {
            JsValue::undefined()
        } else {
            JsValue::from_json(&serde_json::from_str(payload)?, &mut context).map_err(|e| anyhow::anyhow!("{e}"))?
        };
        context
            .register_global_property(js_string!("args"), args, Attribute::all())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut engine = Self { context, result: None };
        HOST.with(|host| {
            let mut host = host.borrow_mut();
            host.active = true;
            host.total = total;
        });
        let value = engine.context.eval(Source::from_bytes(script.as_bytes())).map_err(|e| message_of(&e))?;

        engine.result = value.as_object().and_then(|object| JsPromise::from_object(object.clone()).ok());
        Ok(engine)
    }

    fn settle(&mut self, call: WorkerCall) -> Result<()> {
        if call.status == "superseded" {
            HOST.with(|host| host.borrow_mut().spent += call.tokens);
            return Ok(());
        }
        let Some(Pending { pair, optional, .. }) = HOST.with(|host| host.borrow_mut().pending.remove(&call.index))
        else {
            if HOST.with(|host| host.borrow().cancelled.contains(&call.index)) {
                return Ok(());
            }
            bail!(DRIFT);
        };
        HOST.with(|host| host.borrow_mut().spent += call.tokens);
        let context = &mut self.context;
        let (function, value) = if call.status == "done" {
            (pair.resolve, typed_value(context, &call.output.unwrap_or_default(), call.schema.as_deref()))
        } else if optional && matches!(call.status.as_str(), "failed" | "skipped") {
            (pair.resolve, JsValue::null())
        } else {
            let message = call.error.unwrap_or_else(|| "This workflow's script didn't finish".into());
            note_fatal(&message);
            (pair.reject, js_string!(message).into())
        };
        function.call(&JsValue::undefined(), &[value], context).map_err(|e| message_of(&e))?;
        Ok(())
    }

    pub fn slice(&mut self, calls: Vec<WorkerCall>) -> Result<WorkerReply> {
        self.context.run_jobs().map_err(|e| message_of(&e))?;
        for call in calls {
            self.settle(call)?;
            self.context.run_jobs().map_err(|e| message_of(&e))?;
        }
        let output = match self.result.as_ref().map(JsPromise::state) {
            Some(PromiseState::Rejected(error)) => {
                note_fatal(&error.to_string(&mut self.context).map(|s| s.to_std_string_lossy()).unwrap_or_default());
                None
            }
            Some(PromiseState::Fulfilled(value)) => Some(returned(&value, &mut self.context)),
            Some(PromiseState::Pending) if HOST.with(|host| host.borrow().pending.is_empty()) => {
                // No outstanding host call can wake this promise.
                note_fatal("This workflow's script didn't finish");
                None
            }
            _ => None,
        };
        Ok(HOST.with(|host| {
            let mut host = host.borrow_mut();
            if output.is_some() || host.fatal.is_some() {
                // A returned script has no continuation left to wake.
                let timers: Vec<_> = host.pending.iter().filter(|(_, p)| p.timer).map(|(i, _)| *i).collect();
                for index in timers {
                    host.pending.remove(&index);
                    host.cancelled.push(index);
                }
            }
            WorkerReply {
                cancelled: host.cancelled.clone(),
                fresh: std::mem::take(&mut host.fresh),
                notes: host.notes.clone(),
                pending: !host.pending.is_empty(),
                phase: host.phase.clone(),
                fatal: host.fatal.clone(),
                output,
                error: None,
            }
        }))
    }
}

pub fn answer(engine: &mut Option<Engine>, request: WorkerRequest) -> Result<WorkerReply> {
    if let Some(engine) = engine {
        engine.slice(request.calls)
    } else {
        let mut start = Engine::start(&request.script, &request.payload, request.total)?;
        let reply = start.slice(request.calls)?;
        *engine = Some(start);
        Ok(reply)
    }
}

fn note_fatal(message: &str) {
    let message = clip(message, MAX_ERROR_CHARS);
    let message = if message.is_empty() { "This workflow's script didn't finish".into() } else { message };
    HOST.with(|host| {
        let mut host = host.borrow_mut();
        if host.fatal.is_none() {
            host.fatal = Some(message);
        }
    });
}

fn seal(context: &mut Context) -> Result<()> {
    let global = context.global_object().clone();
    for name in ["Date", "eval", "Function", "setTimeout", "setInterval", "queueMicrotask", "fetch", "WebSocket"] {
        let _ = global.delete_property_or_throw(js_string!(name), context);
    }
    let math = global.get(js_string!("Math"), context).map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(math) = math.as_object() {
        let _ = math.delete_property_or_throw(js_string!("random"), context);
    }
    Ok(())
}

fn register(context: &mut Context, total: Option<i64>) -> Result<()> {
    for (name, length, function) in [
        (
            "__spent",
            0,
            NativeFunction::from_fn_ptr(|_, _, _| Ok(HOST.with(|host| JsValue::from(host.borrow().spent as f64)))),
        ),
        ("__timerFailed", 1, NativeFunction::from_fn_ptr(js_timer_failed)),
        ("__timer", 1, NativeFunction::from_fn_ptr(js_timer)),
        ("clearTimeout", 1, NativeFunction::from_fn_ptr(js_cancel)),
        ("agent", 2, NativeFunction::from_fn_ptr(js_agent)),
        ("approval", 1, NativeFunction::from_fn_ptr(js_approval)),
        ("output", 1, NativeFunction::from_fn_ptr(js_output)),
        ("phase", 1, NativeFunction::from_fn_ptr(js_phase)),
        ("log", 1, NativeFunction::from_fn_ptr(js_log)),
        ("match", 2, NativeFunction::from_fn_ptr(js_match)),
    ] {
        context.register_global_callable(js_string!(name), length, function).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let helpers = include_str!("script_helpers.js")
        .replace("TOKEN_LIMIT", &serde_json::to_string(&total)?)
        .replace("MAX_PARALLEL", &MAX_PARALLEL.to_string());
    context.eval(Source::from_bytes(helpers.as_bytes())).map_err(|e| anyhow::anyhow!("{e}"))?;
    let bound = format!(
        "function __codync_json(value, depth) {{ if (depth > {SCRIPT_JSON_DEPTH}) {{ throw new RangeError('too deep'); }} if (value === null || typeof value !== 'object') {{ return value; }} if (Array.isArray(value)) {{ var out = []; for (var i = 0; i < value.length; i++) {{ out.push(__codync_json(value[i], depth + 1)); }} return out; }} var out = {{}}; var keys = Object.keys(value); for (var i = 0; i < keys.length; i++) {{ out[keys[i]] = __codync_json(value[keys[i]], depth + 1); }} return out; }}"
    );
    context.eval(Source::from_bytes(bound.as_bytes())).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

fn one_off(options: Option<&JsValue>, context: &mut Context) -> JsResult<crate::request::Request> {
    let mut request = crate::request::Request::default();
    if let Some(object) = options.and_then(JsValue::as_object) {
        let value = object.get(js_string!("harness"), context)?;
        if !value.is_undefined() {
            request.harness = Some(
                bounded_json(&value, context)
                    .and_then(|v| serde_json::from_value(v).ok())
                    .ok_or_else(|| JsError::from_opaque(js_string!("Invalid harness").into()))?,
            );
        }
        let mut field = |key| Some(object_string(options, key, context)).filter(|s| !s.is_empty());
        request.agent_type = field("agentType");
        request.isolation = field("isolation");
        request.model = field("model");
        request.effort = field("effort");
        let denied = object.get(js_string!("disallowedTools"), context)?;
        if !denied.is_undefined() {
            request.disallowed_tools = bounded_json(&denied, context)
                .and_then(|v| serde_json::from_value(v).ok())
                .ok_or_else(|| JsError::from_opaque(js_string!("invalid workflow tool restrictions").into()))?;
        }
    }
    Ok(request)
}

fn js_agent(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    if HOST.with(|host| {
        let state = host.borrow();
        state.total.is_some_and(|total| state.spent >= total)
    }) {
        return Err(JsError::from_opaque(js_string!("Workflow token budget exhausted").into()));
    }
    let bot = object_string(args.get(1), "bot", context);
    let prompt = arg_string(args, 0);
    let label = object_string(args.get(1), "label", context);
    let schema = agent_schema(args.get(1), context)?;
    let mut phase = object_string(args.get(1), "phase", context);
    if phase.is_empty() {
        phase = HOST.with(|host| host.borrow().phase.clone().unwrap_or_default());
    }
    let worker = if bot.is_empty() {
        let mut request = one_off(args.get(1), context)?;
        request.label = (!label.is_empty()).then(|| label.clone());
        Some(request)
    } else {
        None
    };
    let required = args
        .get(1)
        .and_then(JsValue::as_object)
        .map(|o| o.get(js_string!("required"), context))
        .transpose()?
        .is_some_and(|v| v.to_boolean());
    host_call(
        context,
        HostRequest {
            worker,
            optional: !required,
            kind: "agent".into(),
            bot,
            prompt,
            label,
            phase,
            schema,
            target: String::new(),
            text: String::new(),
        },
    )
}

fn js_approval(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let question = arg_string(args, 0);
    let phase = HOST.with(|host| host.borrow().phase.clone().unwrap_or_default());
    host_call(
        context,
        HostRequest {
            worker: None,
            optional: false,
            kind: "approval".into(),
            bot: String::new(),
            prompt: question,
            label: String::new(),
            phase,
            schema: None,
            target: String::new(),
            text: String::new(),
        },
    )
}

fn js_output(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let target = object_string(args.first(), "target", context);
    let text = object_string(args.first(), "text", context);
    let bot = object_string(args.first(), "bot", context);
    let phase = HOST.with(|host| host.borrow().phase.clone().unwrap_or_default());
    host_call(
        context,
        HostRequest {
            worker: None,
            optional: false,
            kind: "output".into(),
            bot,
            prompt: String::new(),
            label: String::new(),
            phase,
            schema: None,
            target,
            text,
        },
    )
}

#[expect(clippy::unnecessary_wraps, reason = "boa's `NativeFunction` signature returns a `JsResult`")]
fn js_phase(_this: &JsValue, args: &[JsValue], _context: &mut Context) -> JsResult<JsValue> {
    let title = clip(&arg_string(args, 0), 80);
    HOST.with(|host| {
        let mut host = host.borrow_mut();
        host.phase = Some(title.clone());
        host.notes.push(Note { kind: "phase".into(), text: title });
    });
    Ok(JsValue::undefined())
}

#[expect(clippy::unnecessary_wraps, reason = "boa's `NativeFunction` signature returns a `JsResult`")]
fn js_log(_this: &JsValue, args: &[JsValue], _context: &mut Context) -> JsResult<JsValue> {
    let text = clip(&arg_string(args, 0), MAX_TEXT);
    HOST.with(|host| host.borrow_mut().notes.push(Note { kind: "log".into(), text }));
    Ok(JsValue::undefined())
}

#[expect(clippy::unnecessary_wraps, reason = "boa's `NativeFunction` signature returns a `JsResult`")]
fn js_match(_this: &JsValue, args: &[JsValue], _context: &mut Context) -> JsResult<JsValue> {
    let text = arg_string(args, 0);
    let pattern = arg_string(args, 1);
    let matched = regex::Regex::new(&pattern).is_ok_and(|re| re.is_match(&text));
    Ok(JsValue::from(matched))
}

#[expect(clippy::unnecessary_wraps, reason = "boa's native callbacks return a JsResult")]
fn js_timer_failed(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let message = args.first().and_then(|value| value.to_string(context).ok()).map(|s| s.to_std_string_lossy());
    note_fatal(message.as_deref().unwrap_or_default());
    Ok(JsValue::undefined())
}

fn js_timer(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let delay = args.first().map(|v| v.to_i32(context)).transpose()?.unwrap_or_default();
    let wait = host_call(
        context,
        HostRequest { kind: "timer".into(), prompt: delay.max(0).to_string(), ..HostRequest::default() },
    )?;
    let index = HOST.with(|host| host.borrow().index);
    Ok(boa_engine::object::builtins::JsArray::from_iter([JsValue::from(index), wait], context).into())
}

fn js_cancel(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(id) = args.first() else { return Ok(JsValue::undefined()) };
    let index = id.to_i32(context)?;
    HOST.with(|host| {
        let mut host = host.borrow_mut();
        let index = i64::from(index);
        if host.pending.get(&index).is_some_and(|p| p.timer) {
            host.pending.remove(&index);
            host.cancelled.push(index);
        }
    });
    Ok(JsValue::undefined())
}

#[derive(Default)]
struct HostRequest {
    worker: Option<crate::request::Request>,
    optional: bool,
    kind: String,
    bot: String,
    prompt: String,
    label: String,
    phase: String,
    schema: Option<String>,
    target: String,
    text: String,
}

fn host_call(context: &mut Context, request: HostRequest) -> JsResult<JsValue> {
    let (promise, resolvers) = JsPromise::new_pending(context);
    let index = HOST.with(|host| {
        let mut host = host.borrow_mut();
        if host.fatal.is_some() {
            return Err("stop");
        }
        host.index += 1;
        if host.index > MAX_SCRIPT_CALLS {
            host.fatal = Some("This run called for too many steps".into());
            return Err("cap");
        }
        Ok(host.index)
    });
    let Ok(index) = index else {
        resolvers.reject.call(
            &JsValue::undefined(),
            &[js_string!("This workflow's script didn't finish").into()],
            context,
        )?;
        return Ok(promise.into());
    };
    let mut fail = None;
    if request.kind == "agent" && request.prompt.trim().is_empty() {
        fail = Some("The step didn't include a prompt".into());
        note_fatal("The step didn't include a prompt");
    }
    let text = request.text.clone();
    let kind = request.kind.clone();
    HOST.with(|host| {
        host.borrow_mut().fresh.push(Fresh {
            index,
            worker: request.worker,
            optional: request.optional,
            kind: request.kind,
            bot: request.bot,
            prompt: request.prompt,
            label: request.label,
            phase: request.phase,
            schema: request.schema,
            target: request.target,
            text: text.clone(),
            fail,
        });
    });
    if kind == "output" {
        resolvers.resolve.call(&JsValue::undefined(), &[js_string!(text).into()], context)?;
    }
    if kind != "output" {
        HOST.with(|host| {
            host.borrow_mut()
                .pending
                .insert(index, Pending { pair: resolvers, optional: request.optional, timer: kind == "timer" })
        });
    }
    Ok(promise.into())
}

fn typed_value(context: &mut Context, output: &str, schema: Option<&str>) -> JsValue {
    if schema.is_some()
        && let Ok(parsed) = serde_json::from_str::<Value>(output)
        && let Ok(value) = JsValue::from_json(&parsed, context)
    {
        return value;
    }
    js_string!(output).into()
}

fn returned(value: &JsValue, context: &mut Context) -> String {
    if value.is_undefined() || value.is_null() {
        return String::new();
    }
    if let Some(text) = value.as_string() {
        return text.to_std_string_lossy();
    }
    if let Some(value) = bounded_json(value, context) {
        value.to_string()
    } else {
        note_fatal("This workflow's script returned a value that is too deep");
        String::new()
    }
}

fn bounded_json(value: &JsValue, context: &mut Context) -> Option<Value> {
    let global = context.global_object().clone();
    let function = global.get(js_string!("__codync_json"), context).ok()?;
    let function = function.as_object()?;
    let walked = function.call(&JsValue::undefined(), &[value.clone(), JsValue::from(0)], context).ok()?;
    walked.to_json(context).ok().flatten()
}

pub fn rewrite(src: &str) -> Result<String> {
    let (_, body) = super::script::format::parts(src)?;
    Ok(format!("(async function () {{\n{body}\n}})()\n"))
}

fn arg_string(args: &[JsValue], index: usize) -> String {
    args.get(index).and_then(JsValue::as_string).map(|s| s.to_std_string_lossy()).unwrap_or_default()
}

fn object_string(value: Option<&JsValue>, key: &str, context: &mut Context) -> String {
    let Some(object) = value.and_then(JsValue::as_object) else { return String::new() };
    object
        .get(js_string!(key), context)
        .ok()
        .and_then(|v| v.as_string().map(|s| s.to_std_string_lossy()))
        .unwrap_or_default()
}

fn agent_schema(options: Option<&JsValue>, context: &mut Context) -> JsResult<Option<String>> {
    let Some(object) = options.and_then(JsValue::as_object) else { return Ok(None) };
    let value = object.get(js_string!("schema"), context)?;
    if value.is_undefined() {
        return Ok(None);
    }
    // A computed schema must be checked before dispatch too. Never drop an unreadable constraint.
    let Some(schema) = bounded_json(&value, context).filter(|schema| validator(schema).is_ok()) else {
        note_fatal("The step didn't match the expected shape");
        return Err(JsError::from_opaque(js_string!("Invalid schema").into()));
    };
    Ok(Some(schema.to_string()))
}

pub fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn message_of(error: &JsError) -> anyhow::Error {
    let _ = error;
    anyhow::anyhow!("This workflow's script didn't finish")
}

/// Why a step's reply `output` doesn't match its `schema`, for the bot asked again; `None` when it does.
pub fn schema_miss(schema: &str, output: &str) -> Option<String> {
    let Ok(schema) = serde_json::from_str::<Value>(schema) else {
        return Some("The schema itself can't be read".into());
    };
    let Ok(check) = validator(&schema) else { return Some("The schema itself can't be read".into()) };
    match serde_json::from_str::<Value>(output) {
        Ok(value) => check.validate(&value).err().map(|error| clip(&error.to_string(), MAX_ERROR_CHARS)),
        Err(error) => Some(format!("It isn't JSON alone ({error})")),
    }
}

#[cfg(test)]
mod tests {
    use super::Engine;
    #[test]
    fn unfinished_promises_are_released_before_the_engine_goes_away() {
        let engine = Engine::start("approval('wait')", "", None).unwrap();
        assert_eq!(super::HOST.with(|host| host.borrow().pending.len()), 1);
        drop(engine);
        assert_eq!(super::HOST.with(|host| host.borrow().pending.len()), 0);
        assert!(Engine::start("approval('wait'); throw 'failed'", "", None).is_err());
        assert_eq!(super::HOST.with(|host| host.borrow().pending.len()), 0);
    }
}
