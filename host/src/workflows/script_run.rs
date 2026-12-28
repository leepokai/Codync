//! Replay a frozen script. Each replay is a new realm. A finished call is not sent again.

use super::graph::BotState;
use super::limits::{
    MAX_ERROR_CHARS, MAX_INPUT, MAX_PARALLEL, MAX_SCRIPT_CALLS, MAX_STAGES, MAX_TEXT, SCRIPT_JSON_DEPTH,
    SCRIPT_LOOP_LIMIT, SCRIPT_RECURSION_LIMIT, SCRIPT_STACK_LIMIT,
};
use super::model::{OutputTarget, new_id};
use super::run::{self, Effects, Push};
use super::script_child::{self, ChildEnd, WorkerCall, WorkerFresh, WorkerNote, WorkerReply, WorkerRequest};
use super::store;
use crate::hub::Hub;
use crate::remote::push::AlertKind;
use crate::store::{EntryKind, Lane, now_ms};
use anyhow::{Result, bail};
use boa_engine::object::builtins::JsPromise;
use boa_engine::property::Attribute;
use boa_engine::vm::RuntimeLimits;
use boa_engine::{Context, JsError, JsNativeError, JsResult, JsValue, NativeFunction, Source, js_string};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

struct Call {
    status: String,
    output: Option<String>,
    error: Option<String>,
    schema: Option<String>,
}

struct Note {
    kind: String,
    text: String,
}

struct Fresh {
    index: i64,
    kind: String,
    bot: String,
    prompt: String,
    label: String,
    phase: String,
    schema: Option<String>,
    target: String,
    text: String,
    fail: Option<String>,
}

struct Host {
    index: i64,
    calls: HashMap<i64, Call>,
    fresh: Vec<Fresh>,
    notes: Vec<Note>,
    fatal: Option<String>,
    phase: Option<String>,
    output: Option<String>,
    /// While a parallel or pipeline stage is starting, a cached failure must not stop the other calls.
    defer_fatal: bool,
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host {
        index: 0,
        calls: HashMap::new(),
        fresh: Vec::new(),
        notes: Vec::new(),
        fatal: None,
        phase: None,
        output: None,
        defer_fatal: false,
    });
}

pub fn replay(hub: &Hub, run_id: &str) -> Result<()> {
    let claim = ReplayClaim::acquire(hub, run_id);
    let outcome = replay_child(hub, run_id);
    let committed = {
        let _gate = hub.workflows.enter();
        replay_commit(hub, run_id, outcome)
    };
    drop(claim);
    committed
}

/// One replay at a time. Dropping this releases the run so the next replay can start.
struct ReplayClaim<'a> {
    hub: &'a Hub,
    run_id: String,
}

impl<'a> ReplayClaim<'a> {
    fn acquire(hub: &'a Hub, run_id: &str) -> Self {
        loop {
            if hub.workflows.claim_replay(run_id) {
                return Self { hub, run_id: run_id.to_owned() };
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

impl Drop for ReplayClaim<'_> {
    fn drop(&mut self) {
        self.hub.workflows.release_replay(&self.run_id);
    }
}

fn run_open(status: &str) -> bool {
    !matches!(status, "stopping" | "stopped" | "failed" | "done")
}

enum ReplayBody {
    Idle,
    Failed(String),
    Ready(Host),
}

fn replay_child(hub: &Hub, run_id: &str) -> Result<ReplayBody> {
    let Some(row) = load_run(&hub.store, run_id)? else { return Ok(ReplayBody::Idle) };
    if !run_open(&row.status) {
        return Ok(ReplayBody::Idle);
    }
    let calls = load_calls(&hub.store, run_id)?;
    let script = rewrite(&row.script);
    match interpret(script, row.payload, calls) {
        Ok(host) => Ok(ReplayBody::Ready(host)),
        Err(error) => {
            if let Some(end) = error.downcast_ref::<ChildEnd>() {
                end.report(hub);
            }
            Ok(ReplayBody::Failed(error.to_string()))
        }
    }
}

fn replay_commit(hub: &Hub, run_id: &str, outcome: Result<ReplayBody>) -> Result<()> {
    let body = outcome?;
    let Some(row) = load_run(&hub.store, run_id)? else { return Ok(()) };
    if !run_open(&row.status) {
        return Ok(());
    }
    match body {
        ReplayBody::Idle => Ok(()),
        ReplayBody::Failed(error) => {
            finish(hub, &row, "failed", Some(&error), None)?;
            hub.emit_workflow(
                json!({"type": "workflow", "change": "run", "workflowId": row.workflow, "runId": run_id}),
            );
            Ok(())
        }
        ReplayBody::Ready(host) => apply(hub, &row, &host),
    }
}

struct RunInfo {
    graph: super::model::Graph,
    id: String,
    workflow: String,
    title: String,
    script: String,
    payload: String,
    status: String,
}

fn load_run(store: &crate::store::Store, id: &str) -> Result<Option<RunInfo>> {
    store.with_immediate(|tx| {
        let row = tx
            .query_row(
                "SELECT r.workflow_id, w.title, r.script_text, COALESCE(r.payload, ''), r.status, COALESCE(r.exec, 'graph'), r.graph_json
                 FROM workflow_runs r JOIN workflows w ON w.id = r.workflow_id WHERE r.id = ?1",
                [id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?)),
            )
            .optional()?;
        let Some((workflow, title, script, payload, status, exec, graph)) = row else { return Ok(None) };
        if exec != "script" {
            return Ok(None);
        }
        Ok(Some(RunInfo { graph: serde_json::from_str(&graph)?, id: id.to_owned(), workflow, title, script, payload, status }))
    })
}

fn load_calls(store: &crate::store::Store, run_id: &str) -> Result<HashMap<i64, Call>> {
    store.with_immediate(|tx| {
        let mut st = tx.prepare(
            "SELECT node_id, status, output, error, schema_json, attempt FROM workflow_steps WHERE run_id = ?1 ORDER BY attempt",
        )?;
        let rows = st.query_map([run_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })?;
        let mut calls = HashMap::new();
        for row in rows {
            let (node, status, output, error, schema, _) = row?;
            let Some(index) = node.strip_prefix("call-").and_then(|n| n.parse().ok()) else { continue };
            calls.insert(index, Call { status, output, error, schema });
        }
        Ok(calls)
    })
}

fn interpret_local(script: &str, payload: String, calls: HashMap<i64, Call>) -> Result<Host> {
    let run = || {
        HOST.with(|host| {
            *host.borrow_mut() = Host {
                index: 0,
                calls,
                fresh: Vec::new(),
                notes: Vec::new(),
                fatal: None,
                phase: None,
                output: None,
                defer_fatal: false,
            };
        });
        let mut context = Context::builder().build().map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut limits = RuntimeLimits::default();
        limits.set_loop_iteration_limit(SCRIPT_LOOP_LIMIT);
        limits.set_recursion_limit(SCRIPT_RECURSION_LIMIT);
        limits.set_stack_size_limit(SCRIPT_STACK_LIMIT);
        context.set_runtime_limits(limits);
        seal(&mut context)?;
        register(&mut context)?;
        let args = boa_engine::object::JsObject::with_null_proto();
        args.set(js_string!("input"), js_string!(payload), false, &mut context).map_err(|e| anyhow::anyhow!("{e}"))?;
        context
            .register_global_property(js_string!("args"), args, Attribute::all())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let value = context.eval(Source::from_bytes(script.as_bytes())).map_err(|e| message_of(&e))?;
        context.run_jobs().map_err(|e| message_of(&e))?;
        if let Some(object) = value.as_object()
            && let Ok(promise) = JsPromise::from_object(object.clone())
        {
            match promise.state() {
                boa_engine::builtins::promise::PromiseState::Rejected(error) => {
                    note_fatal(&error.to_string(&mut context).map(|s| s.to_std_string_lossy()).unwrap_or_default());
                }
                boa_engine::builtins::promise::PromiseState::Fulfilled(value) => {
                    let text = returned(&value, &mut context);
                    HOST.with(|host| host.borrow_mut().output = Some(text));
                }
                boa_engine::builtins::promise::PromiseState::Pending => {}
            }
        }
        Ok::<_, anyhow::Error>(HOST.with(|host| host.borrow().snapshot()))
    };
    run()
}

/// One replay, in this process. The host command runs this in a child so a script cannot hold the
/// async runtime or the workflow gate. Tests call it directly.
fn interpret_here(script: &str, payload: String, calls: HashMap<i64, Call>) -> Result<Host> {
    interpret_local(script, payload, calls)
}

fn interpret(script: String, payload: String, calls: HashMap<i64, Call>) -> Result<Host> {
    if cfg!(test) {
        return interpret_here(&script, payload, calls);
    }
    let request = WorkerRequest {
        script,
        payload,
        calls: calls
            .into_iter()
            .map(|(index, call)| WorkerCall {
                index,
                status: call.status,
                output: call.output,
                error: call.error,
                schema: call.schema,
            })
            .collect(),
    };
    let reply = script_child::run(&request)?;
    if let Some(error) = reply.error {
        bail!(error);
    }
    Ok(Host {
        index: 0,
        calls: HashMap::new(),
        fresh: reply.fresh.into_iter().map(WorkerFresh::into_fresh).collect(),
        notes: reply.notes.into_iter().map(|note| Note { kind: note.kind, text: note.text }).collect(),
        fatal: reply.fatal,
        phase: reply.phase,
        output: reply.output,
        defer_fatal: false,
    })
}

/// The `workflow-script` child's side of `interpret`: one replay of `request`, as its reply.
pub(super) fn answer(request: WorkerRequest) -> WorkerReply {
    let calls = request
        .calls
        .into_iter()
        .map(|call| {
            (call.index, Call { status: call.status, output: call.output, error: call.error, schema: call.schema })
        })
        .collect();
    match interpret_here(&request.script, request.payload, calls) {
        Ok(host) => WorkerReply {
            fresh: host.fresh.into_iter().map(WorkerFresh::from_fresh).collect(),
            notes: host.notes.into_iter().map(|note| WorkerNote { kind: note.kind, text: note.text }).collect(),
            fatal: host.fatal,
            phase: host.phase,
            output: host.output,
            error: None,
        },
        Err(error) => WorkerReply {
            fresh: Vec::new(),
            notes: Vec::new(),
            fatal: None,
            phase: None,
            output: None,
            error: Some(error.to_string()),
        },
    }
}

impl WorkerFresh {
    fn from_fresh(fresh: Fresh) -> Self {
        Self {
            index: fresh.index,
            kind: fresh.kind,
            bot: fresh.bot,
            prompt: fresh.prompt,
            label: fresh.label,
            phase: fresh.phase,
            schema: fresh.schema,
            target: fresh.target,
            text: fresh.text,
            fail: fresh.fail,
        }
    }

    fn into_fresh(self) -> Fresh {
        Fresh {
            index: self.index,
            kind: self.kind,
            bot: self.bot,
            prompt: self.prompt,
            label: self.label,
            phase: self.phase,
            schema: self.schema,
            target: self.target,
            text: self.text,
            fail: self.fail,
        }
    }
}

impl Host {
    fn snapshot(&self) -> Host {
        Host {
            index: self.index,
            calls: HashMap::new(),
            fresh: self.fresh.iter().map(Fresh::copy).collect(),
            notes: self.notes.iter().map(|n| Note { kind: n.kind.clone(), text: n.text.clone() }).collect(),
            fatal: self.fatal.clone(),
            phase: self.phase.clone(),
            output: self.output.clone(),
            defer_fatal: false,
        }
    }
}

impl Fresh {
    fn copy(&self) -> Fresh {
        Fresh {
            index: self.index,
            kind: self.kind.clone(),
            bot: self.bot.clone(),
            prompt: self.prompt.clone(),
            label: self.label.clone(),
            phase: self.phase.clone(),
            schema: self.schema.clone(),
            target: self.target.clone(),
            text: self.text.clone(),
            fail: self.fail.clone(),
        }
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
    for name in
        ["Date", "eval", "Function", "setTimeout", "setInterval", "queueMicrotask", "fetch", "WebSocket", "RegExp"]
    {
        let _ = global.delete_property_or_throw(js_string!(name), context);
    }
    if let Ok(string) = global.get(js_string!("String"), context)
        && let Some(string) = string.as_object()
        && let Ok(proto) = string.get(js_string!("prototype"), context)
        && let Some(proto) = proto.as_object()
    {
        let thrower = NativeFunction::from_fn_ptr(|_this, _args, _context| {
            Err(JsNativeError::typ().with_message("This script uses \"RegExp\", which isn't available").into())
        });
        for name in ["match", "matchAll", "replace", "replaceAll", "search"] {
            let function = JsValue::from(thrower.clone().to_js_function(context.realm()));
            let _ = proto.set(js_string!(name), function, false, context);
        }
    }
    let math = global.get(js_string!("Math"), context).map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(math) = math.as_object() {
        let _ = math.delete_property_or_throw(js_string!("random"), context);
    }
    Ok(())
}

fn register(context: &mut Context) -> Result<()> {
    for (name, length, function) in [
        ("agent", 2, NativeFunction::from_fn_ptr(js_agent)),
        ("approval", 1, NativeFunction::from_fn_ptr(js_approval)),
        ("output", 1, NativeFunction::from_fn_ptr(js_output)),
        ("phase", 1, NativeFunction::from_fn_ptr(js_phase)),
        ("log", 1, NativeFunction::from_fn_ptr(js_log)),
        ("parallel", 1, NativeFunction::from_fn_ptr(js_parallel)),
        ("pipeline", 2, NativeFunction::from_fn_ptr(js_pipeline)),
        ("match", 2, NativeFunction::from_fn_ptr(js_match)),
    ] {
        context.register_global_callable(js_string!(name), length, function).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let bound = format!(
        "function __codync_json(value, depth) {{ if (depth > {SCRIPT_JSON_DEPTH}) {{ throw new RangeError('too deep'); }} if (value === null || typeof value !== 'object') {{ return value; }} if (Array.isArray(value)) {{ var out = []; for (var i = 0; i < value.length; i++) {{ out.push(__codync_json(value[i], depth + 1)); }} return out; }} var out = {{}}; var keys = Object.keys(value); for (var i = 0; i < keys.length; i++) {{ out[keys[i]] = __codync_json(value[keys[i]], depth + 1); }} return out; }}"
    );
    context.eval(Source::from_bytes(bound.as_bytes())).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

fn js_agent(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let bot = arg_string(args, 0);
    let prompt = arg_string(args, 1);
    let label = object_string(args.get(2), "label", context);
    let schema = object_json(args.get(2), "schema", context);
    let phase = HOST.with(|host| host.borrow().phase.clone().unwrap_or_default());
    host_call(
        context,
        HostRequest {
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
    let bot = object_string(args.first(), "botId", context);
    let phase = HOST.with(|host| host.borrow().phase.clone().unwrap_or_default());
    host_call(
        context,
        HostRequest {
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

fn js_parallel(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(object) = args.first().and_then(JsValue::as_object) else {
        note_fatal("This parallel didn't get a list of steps");
        return Err(JsNativeError::typ().with_message("This parallel didn't get a list of steps").into());
    };
    let length = js_len(object.get(js_string!("length"), context)?.as_number().unwrap_or(0.0));
    if length > MAX_PARALLEL {
        note_fatal("Too many steps at once");
        return Err(JsNativeError::typ().with_message("Too many steps at once").into());
    }
    if HOST.with(|host| host.borrow().fatal.is_some()) {
        return Ok(pending_promise(context));
    }
    let mut called = Vec::new();
    let defer = DeferFatal::start();
    for index in 0..length {
        let item = object.get(index, context)?;
        let Some(func) = item.as_object() else {
            note_fatal("This parallel didn't get a list of steps");
            break;
        };
        called.push(func.call(&JsValue::undefined(), &[], context)?);
        context.run_jobs()?;
    }
    drop(defer);
    let mut values = Vec::new();
    let mut pending = false;
    for value in called {
        let Some(value) = await_settled(value, context) else {
            pending = true;
            continue;
        };
        values.push(value);
    }
    if pending {
        return Ok(pending_promise(context));
    }
    Ok(boa_engine::object::builtins::JsArray::from_iter(values, context).into())
}

fn js_pipeline(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let Some(items) = args.first().and_then(JsValue::as_object) else {
        note_fatal("The pipeline didn't get a list");
        return Err(JsNativeError::typ().with_message("The pipeline didn't get a list").into());
    };
    let stages: Vec<JsValue> = args.iter().skip(1).cloned().collect();
    if stages.is_empty() || stages.len() > MAX_STAGES {
        note_fatal("Too many stages");
        return Err(JsNativeError::typ().with_message("Too many stages").into());
    }
    let count = js_len(items.get(js_string!("length"), context)?.as_number().unwrap_or(0.0));
    if count > MAX_PARALLEL {
        note_fatal("Too many steps at once");
        return Err(JsNativeError::typ().with_message("Too many steps at once").into());
    }
    let mut current = Vec::new();
    for index in 0..count {
        current.push(items.get(index, context)?);
    }
    for stage in &stages {
        let Some(func) = stage.as_object() else {
            note_fatal("Too many stages");
            break;
        };
        if HOST.with(|host| host.borrow().fatal.is_some()) {
            break;
        }
        let mut called = Vec::new();
        let defer = DeferFatal::start();
        for (index, value) in current.iter().enumerate() {
            called.push(func.call(&JsValue::undefined(), &[value.clone(), JsValue::from(index)], context)?);
            context.run_jobs()?;
        }
        drop(defer);
        let mut next = Vec::new();
        let mut pending = false;
        for value in called {
            let Some(settled) = await_settled(value, context) else {
                pending = true;
                continue;
            };
            next.push(settled);
        }
        if pending {
            return Ok(pending_promise(context));
        }
        current = next;
    }
    Ok(boa_engine::object::builtins::JsArray::from_iter(current, context).into())
}

struct HostRequest {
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
        if host.fatal.is_some() && !host.defer_fatal {
            return Err("stop");
        }
        host.index += 1;
        if host.index > MAX_SCRIPT_CALLS {
            host.fatal = Some("This run called for too many steps".into());
            return Err("cap");
        }
        let index = host.index;
        if let Some(call) = host.calls.get(&index) {
            return Ok((
                index,
                Some((call.status.clone(), call.output.clone(), call.error.clone(), call.schema.clone())),
            ));
        }
        Ok((index, None))
    });
    let Ok((index, cached)) = index else {
        resolvers.reject.call(
            &JsValue::undefined(),
            &[js_string!("This workflow's script didn't finish").into()],
            context,
        )?;
        return Ok(promise.into());
    };
    if let Some((status, output, error, schema)) = cached {
        if status == "done" {
            let value = typed_value(context, &output.unwrap_or_default(), schema.as_deref());
            resolvers.resolve.call(&JsValue::undefined(), &[value], context)?;
        } else if status == "failed" || status == "stopped" {
            let message = error.unwrap_or_else(|| "This workflow's script didn't finish".into());
            let defer = HOST.with(|host| host.borrow().defer_fatal);
            if !defer {
                note_fatal(&message);
            }
            resolvers.reject.call(&JsValue::undefined(), &[js_string!(message).into()], context)?;
        }
        return Ok(promise.into());
    }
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

/// Keeps a cached failure from stopping the other calls in the same parallel or pipeline stage.
struct DeferFatal;

impl DeferFatal {
    fn start() -> Self {
        HOST.with(|host| host.borrow_mut().defer_fatal = true);
        Self
    }
}

impl Drop for DeferFatal {
    fn drop(&mut self) {
        HOST.with(|host| host.borrow_mut().defer_fatal = false);
    }
}

fn await_settled(value: JsValue, context: &mut Context) -> Option<JsValue> {
    let Some(object) = value.as_object() else { return Some(value) };
    let Ok(promise) = JsPromise::from_object(object.clone()) else { return Some(value) };
    match promise.state() {
        boa_engine::builtins::promise::PromiseState::Fulfilled(value) => Some(value),
        boa_engine::builtins::promise::PromiseState::Rejected(error) => {
            let message = error.to_string(context).map(|text| text.to_std_string_lossy()).unwrap_or_default();
            note_fatal(&message);
            None
        }
        boa_engine::builtins::promise::PromiseState::Pending => None,
    }
}

fn pending_promise(context: &mut Context) -> JsValue {
    JsPromise::new_pending(context).0.into()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "float to integer, which std can't check: `value` is clamped to 0..=u32::MAX first"
)]
fn js_len(value: f64) -> usize {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    value.min(f64::from(u32::MAX)) as usize
}

/// The first attempt uses `script:{run}:{index}`. A retry leaves that row in place, so it
/// takes a new id and the failed attempt stays findable.
fn script_request(canonical: &str, step: &str, taken: bool) -> String {
    if taken { format!("{canonical}:{step}") } else { canonical.to_owned() }
}

fn apply(hub: &Hub, run: &RunInfo, host: &Host) -> Result<()> {
    let mut effects = Effects { agents: Vec::new(), pushes: Vec::new() };
    let now = now_ms();
    let mut output_error: Option<String> = None;
    for fresh in &host.fresh {
        let step = new_id();
        let node = format!("call-{}", fresh.index);
        let missing_chat = fresh.kind == "output"
            && fresh.fail.is_none()
            && OutputTarget::parse(Some(&fresh.target)).is_chat()
            && !matches!(store::bot_state(&hub.store, fresh.bot.trim()), BotState::Ok);
        let (status, output, error) = if let Some(fail) = &fresh.fail {
            ("failed", None, Some(fail.clone()))
        } else if missing_chat {
            output_error = Some("Choose a bot for this step".into());
            ("failed", None, Some("Choose a bot for this step".into()))
        } else if fresh.kind == "output" {
            ("done", Some(clip(&fresh.text, MAX_TEXT)), None)
        } else if fresh.kind == "approval" {
            ("approval", None, None)
        } else {
            ("running", None, None)
        };
        let prompt = clip(&if fresh.kind == "output" { fresh.text.clone() } else { fresh.prompt.clone() }, MAX_INPUT);
        let truncated = i64::from(prompt.chars().count() >= MAX_INPUT);
        // A retry keeps the failed row and its request id. This attempt needs its own.
        let canonical = format!("script:{}:{}", run.id, fresh.index);
        hub.store.with_immediate(|tx| {
            let taken: i64 = tx.query_row(
                "SELECT COUNT(*) FROM workflow_steps WHERE workflow_id = ?1 AND request_id = ?2",
                params![run.workflow, canonical],
                |r| r.get(0),
            )?;
            let request = script_request(&canonical, &step, taken > 0);
            tx.execute(
                "INSERT INTO workflow_steps(id, workflow_id, run_id, node_id, kind, status, attempt, request_id, input, output, error, bot_id, passes, truncated, label, phase, schema_json, created_at, updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,1,?7,?8,?9,?10,?11,1,?12,?13,?14,?15,?16,?16)",
                params![
                    step, run.workflow, run.id, node, fresh.kind, status, request, prompt, output, error,
                    fresh.bot.trim(), truncated, clip(&fresh.label, 80), clip(&fresh.phase, 80), fresh.schema, now
                ],
            )?;
            Ok(())
        })?;
        if fresh.kind == "agent" && status == "running" {
            effects.agents.push((fresh.bot.clone(), step.clone()));
        }
        if fresh.kind == "approval"
            && let Some(bot) = anchor(hub, &run.graph)
        {
            effects.pushes.push(Push {
                bot,
                title: run.title.clone(),
                body: clip(&fresh.prompt, 180),
                ours: false,
                kind: AlertKind::NeedsInput,
                workflow: run.workflow.clone(),
                run: Some(run.id.clone()),
                step: step.clone(),
            });
        }
        if fresh.kind == "output" && status == "done" {
            deliver_output(hub, run, &step, &fresh.bot, &fresh.target, &prompt, &mut effects)?;
        }
    }
    replace_notes(hub, &run.id, &host.notes, now)?;
    if let Some(phase) = &host.phase {
        hub.emit_workflow(
            json!({"type": "workflow", "change": "phase", "workflowId": run.workflow, "runId": run.id, "phase": phase}),
        );
    }
    let failed = host.fatal.clone().or(output_error);
    let busy =
        host.fresh.iter().any(|fresh| fresh.fail.is_none() && (fresh.kind == "agent" || fresh.kind == "approval"))
            || waiting(&hub.store, &run.id)?;
    if let Some(message) = failed {
        if busy {
            set_status(hub, &run.id, "running")?;
        } else {
            finish(hub, run, "failed", Some(&message), None)?;
        }
    } else if host.fresh.iter().any(|f| f.kind == "approval" && f.fail.is_none()) {
        set_status(hub, &run.id, "approval")?;
    } else if host.fresh.iter().any(|f| f.kind == "agent" && f.fail.is_none()) || waiting(&hub.store, &run.id)? {
        set_status(hub, &run.id, "running")?;
    } else {
        finish(hub, run, "done", None, host.output.as_deref())?;
    }
    run::dispatch_agents(hub, &effects);
    run::dispatch_pushes(hub, &effects);
    hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": run.workflow, "runId": run.id}));
    Ok(())
}

fn waiting(store: &crate::store::Store, run_id: &str) -> Result<bool> {
    store.with_immediate(|tx| {
        let count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM workflow_steps WHERE run_id = ?1 AND status IN ('running','approval')",
            [run_id],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    })
}

fn deliver_output(
    hub: &Hub,
    run: &RunInfo,
    step: &str,
    bot: &str,
    target: &str,
    text: &str,
    effects: &mut Effects,
) -> Result<()> {
    if OutputTarget::parse(Some(target)).is_chat() {
        if !matches!(store::bot_state(&hub.store, bot), BotState::Ok) {
            bail!("Choose a bot for this step");
        }
        let turn = hub.store.max_turn(bot) + 1;
        let data = json!({"text": text, "workflowId": run.workflow, "runId": run.id, "stepId": step, "notice": "workflow-output"});
        hub.add_entry_once(&format!("workflow-output-{step}"), &Lane::main(bot), EntryKind::Notice, turn, &data)?;
        return Ok(());
    }
    if let Some(bot) = anchor(hub, &run.graph) {
        effects.pushes.push(Push {
            bot,
            title: run.title.clone(),
            body: clip(text, 180),
            ours: false,
            kind: AlertKind::Done,
            workflow: run.workflow.clone(),
            run: Some(run.id.clone()),
            step: step.to_owned(),
        });
    }
    Ok(())
}

fn anchor(hub: &Hub, graph: &super::model::Graph) -> Option<String> {
    graph
        .nodes
        .iter()
        .find_map(|n| {
            if n.kind != super::model::NodeKind::Agent {
                return None;
            }
            let bot = super::model::field_str(&n.fields, "botId").unwrap_or("").trim().to_owned();
            matches!(store::bot_state(&hub.store, &bot), BotState::Ok).then_some(bot)
        })
        .or_else(|| lead(hub))
}

fn lead(hub: &Hub) -> Option<String> {
    hub.store.bots().ok()?.into_iter().find(|bot| bot.config.lead && !bot.deleted).map(|bot| bot.config.id)
}

fn replace_notes(hub: &Hub, run_id: &str, notes: &[Note], now: i64) -> Result<()> {
    hub.store.with_immediate(|tx| {
        tx.execute("DELETE FROM workflow_run_notes WHERE run_id = ?1", [run_id])?;
        for (position, note) in notes.iter().enumerate() {
            tx.execute(
                "INSERT INTO workflow_run_notes(run_id, position, kind, text, at) VALUES(?1,?2,?3,?4,?5)",
                params![run_id, i64::try_from(position).unwrap_or(i64::MAX), note.kind, note.text, now],
            )?;
        }
        Ok(())
    })
}

fn set_status(hub: &Hub, run_id: &str, status: &str) -> Result<()> {
    hub.store.with_immediate(|tx| {
        tx.execute(
            "UPDATE workflow_runs SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![run_id, status, now_ms()],
        )?;
        Ok(())
    })
}

fn finish(hub: &Hub, run: &RunInfo, status: &str, error: Option<&str>, output: Option<&str>) -> Result<()> {
    hub.store.with_immediate(|tx| {
        tx.execute(
            "UPDATE workflow_runs SET status = ?2, error = ?3, output = ?4, ended_at = ?5, updated_at = ?5 WHERE id = ?1",
            params![run.id, status, error, output, now_ms()],
        )?;
        Ok(())
    })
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

fn rewrite(src: &str) -> String {
    let body = strip_export(src, "export const meta", "const meta");
    let body = strip_export(&body, "export default async function", "const __codync_main = async function");
    format!("{body}\n__codync_main({{ agent, parallel, pipeline, phase, log, args, approval, output }})\n")
}

fn strip_export(src: &str, from: &str, to: &str) -> String {
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    while i < src.len() {
        let Some(ch) = src[i..].chars().next() else { break };
        let width = ch.len_utf8();
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == open {
                quote = None;
            }
            i += width;
            continue;
        }
        if ch == '"' || ch == '\'' || ch == '`' {
            quote = Some(ch);
            i += width;
            continue;
        }
        if src[i..].starts_with(from) {
            return format!("{}{}{}", &src[..i], to, &src[i + from.len()..]);
        }
        i += width;
    }
    src.to_owned()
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

fn object_json(value: Option<&JsValue>, key: &str, context: &mut Context) -> Option<String> {
    let object = value.and_then(JsValue::as_object)?;
    let value = object.get(js_string!(key), context).ok()?;
    if value.is_undefined() || value.is_null() {
        return None;
    }
    Some(bounded_json(&value, context)?.to_string())
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn message_of(error: &JsError) -> anyhow::Error {
    let _ = error;
    anyhow::anyhow!("This workflow's script didn't finish")
}

pub fn is_script_run(store: &crate::store::Store, run_id: &str) -> bool {
    store
        .with_immediate(|tx| {
            Ok(tx
                .query_row("SELECT exec FROM workflow_runs WHERE id = ?1", [run_id], |r| r.get::<_, String>(0))
                .optional()?)
        })
        .ok()
        .flatten()
        .is_some_and(|exec| exec == "script")
}

/// Why a step's reply `output` doesn't match its `schema`, for the bot asked again; `None` when it does.
pub fn schema_miss(schema: &str, output: &str) -> Option<String> {
    let Ok(schema) = serde_json::from_str::<Value>(schema) else {
        return Some("The schema itself can't be read".into());
    };
    match serde_json::from_str::<Value>(output) {
        Ok(value) => {
            let mut why = value_miss(&schema, &value, "the value")?;
            why[..1].make_ascii_uppercase();
            Some(why)
        }
        Err(error) => Some(format!("It isn't JSON alone ({error})")),
    }
}

/// Why `value`, which the reader knows as `at`, doesn't match `schema`: the first thing found, opening with `at`.
fn value_miss(schema: &Value, value: &Value, at: &str) -> Option<String> {
    let obj = schema.as_object()?;
    if let Some(kind) = obj.get("type").and_then(Value::as_str) {
        let ok = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            _ => false,
        };
        if !ok {
            return Some(format!("{at} isn't of type {kind}"));
        }
    }
    if let Some(choices) = obj.get("enum").and_then(Value::as_array)
        && !choices.contains(value)
    {
        return Some(format!("{at} isn't one of {}", Value::from(choices.clone())));
    }
    if let Some(items) = obj.get("items") {
        let Some(array) = value.as_array() else { return Some(format!("{at} isn't of type array")) };
        let miss = |(i, item)| value_miss(items, item, &format!("item {i} of {at}"));
        if let Some(why) = (1..).zip(array).find_map(miss) {
            return Some(why);
        }
    }
    let required = obj.get("required").and_then(Value::as_array);
    let props = obj.get("properties").and_then(Value::as_object);
    if required.is_none() && props.is_none() {
        return None;
    }
    let Some(object) = value.as_object() else { return Some(format!("{at} isn't of type object")) };
    let missing = required.into_iter().flatten().filter_map(Value::as_str).find(|key| !object.contains_key(*key));
    if let Some(key) = missing {
        return Some(format!("{at} has no \"{key}\""));
    }
    let props = props?;
    if let Some(key) = object.keys().find(|key| !props.contains_key(*key)) {
        return Some(format!("{at} has \"{key}\", which the schema doesn't"));
    }
    props.iter().find_map(|(key, prop)| value_miss(prop, object.get(key)?, &format!("\"{key}\" in {at}")))
}

pub fn start_script(
    hub: &Hub,
    new: &run::NewRun<'_>,
    summary: &Value,
    snapshot: &super::model::Graph,
) -> Result<String> {
    let run::NewRun { workflow: id, from, source, payload, scheduled_for, key } = *new;
    if let Some(node) = from
        && !snapshot.nodes.iter().any(|n| n.id == node && n.kind == super::model::NodeKind::Trigger)
    {
        bail!("That step is not in this workflow");
    }
    let run_id = new_id();
    let now = now_ms();
    hub.store.with_immediate(|tx| {
        let number: i64 = tx.query_row("SELECT next_run_number FROM workflows WHERE id = ?1", [id], |r| r.get(0))?;
        tx.execute("UPDATE workflows SET next_run_number = ?2 WHERE id = ?1", params![id, number + 1])?;
        tx.execute(
            "INSERT INTO workflow_runs(id, workflow_id, number, trigger_node_id, from_node_id, source, scheduled_for, idempotency_key, revision, graph_json, payload, status, started_at, updated_at, exec, script_text)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'running',?12,?12,'script',?13)",
            params![
                run_id, id, number, from, from, source.as_str(), scheduled_for, key,
                summary["revision"].as_i64().unwrap_or(0), serde_json::to_string(snapshot)?, payload, now,
                summary["script"].as_str().unwrap_or("")
            ],
        )?;
        Ok(())
    })?;
    Ok(run_id)
}

#[cfg(test)]
mod tests {
    use super::{Call, interpret, rewrite, run_open, script_request};
    use crate::workflows::model::NodeKind;
    use crate::workflows::script::generate;
    use crate::workflows::script::tests::{DRAWN, NOT_DRAWN, canvas, saved, saved_over};
    use crate::workflows::walk::tests::calls;
    use std::collections::HashMap;

    #[test]
    fn the_lead_gets_notifications_even_without_a_current_definition() {
        crate::analytics::tests::queued(|hub| {
            let lead = serde_json::json!({"id":"lead","name":"Lead","backend":"claude","cwd":"/tmp","lead":true});
            hub.store.save_bot(&serde_json::from_value(lead).unwrap()).unwrap();
            assert_eq!(super::anchor(hub, &crate::workflows::default_graph()).as_deref(), Some("lead"));
        });
    }

    /// The calls `script` makes when it runs as a script, as `walk::tests::calls` writes them.
    fn scripted(script: &str, said: &str) -> Vec<String> {
        let mut made = Vec::new();
        let mut replies: Vec<(i64, String)> = Vec::new();
        for _ in 0..20 {
            let call = |output: &String| Call {
                status: "done".into(),
                output: Some(output.clone()),
                error: None,
                schema: None,
            };
            let done = replies.iter().map(|(index, output)| (*index, call(output))).collect();
            let host = interpret(rewrite(script), "go".into(), done).unwrap();
            assert_eq!(host.fatal, None, "{script}");
            if host.fresh.is_empty() {
                return made;
            }
            for fresh in host.fresh {
                let (whose, given, reply) = match (fresh.kind.as_str(), fresh.bot.as_str()) {
                    ("agent", "a") => ("a", fresh.prompt, said.to_owned()),
                    ("agent", bot) => (bot, fresh.prompt, format!("from {bot}")),
                    ("approval", _) => ("approval", fresh.prompt, String::new()),
                    _ => (fresh.target.as_str(), fresh.text, String::new()),
                };
                made.push(format!("{whose}: {given}"));
                replies.push((fresh.index, reply));
            }
        }
        panic!("the script doesn't end: {script}");
    }

    #[test]
    fn a_script_the_canvas_draws_makes_the_same_calls_there() {
        for statements in [
            r#"
  const s = await agent("s", "Sum up.");
  const a = await agent("a", args.input);
  if (a.includes("ship")) {
    const b = await agent("b", "Fix it.\n\nInput 1:\n" + a + "\n\nInput 2:\n" + s);
    await output({ target: "notify", text: b });
  } else {
    await approval("Drop it?");
    await output({ target: "notify", text: s });
  }"#,
            r#"
  const a = await agent("a", args.input);
  let r;
  if (a === "ship") {
    const b = await agent("b", a);
    r = b;
  } else if (a.trim() === "") {
    const n = await agent("n", "Ask again.");
    await output({ target: "notify", text: n });
    r = n;
  } else {
    r = a;
  }
  const x = await agent("x", "Wrap up.\n\n" + r);
  if (match(x, "from x")) { await output({ target: "notify", text: x }); }"#,
            r#"
  const tone = "Be brief.";
  let r;
  if (args.input.includes("go")) {
    const a = await agent("a", "Input 1:\n" + args.input + "\n\nInput 2:\n" + tone);
    r = a;
  } else {
    r = args.input;
  }
  if (r.includes("ship")) {
    const b = await agent("b", r);
    await approval("Send it?");
    await output({ target: "chat", botId: "b", text: b });
    r = b;
  }
  await output({ target: "notify", text: r });"#,
        ] {
            let applied = saved(statements);
            assert_eq!(applied.source, "graph", "{statements}");
            for said in ["ship", "hold", ""] {
                assert_eq!(calls(&applied.graph, said), scripted(&applied.script, said), "{said:?}: {statements}");
            }
        }
    }

    #[test]
    fn a_script_that_returns_a_call_it_does_not_await_still_makes_it() {
        for (returned, made) in [
            (r#"agent("b", a)"#, "b: ship"),
            (r#"approval("Send it?")"#, "approval: Send it?"),
            (r#"output({ target: "notify", text: a })"#, "notify: ship"),
        ] {
            let applied = saved(&format!(r#"const a = await agent("a", args.input); return {returned};"#));
            assert_eq!(applied.source, "script", "{returned}");
            assert_eq!(scripted(&applied.script, "ship"), ["a: go", made], "{returned}");
        }
    }

    #[test]
    fn a_loop_and_a_catch_run_with_the_names_they_make() {
        let applied = saved(
            r#"
  const replies = [];
  for (const word of ["x", "y"]) { replies.push(await agent("b", word)); }
  for (let i = 0; i < replies.length; i++) { await agent("c", i + " " + replies[i]); }
  try { JSON.parse("{"); } catch (e) { await output({ target: "notify", text: e.name }); }"#,
        );
        assert_eq!(
            scripted(&applied.script, ""),
            ["b: x", "b: y", "c: 0 from b", "c: 1 from b", "notify: SyntaxError"]
        );
    }

    #[test]
    fn the_script_of_a_canvas_makes_the_calls_the_canvas_makes() {
        for written in DRAWN.into_iter().chain(NOT_DRAWN) {
            let canvas = canvas(written);
            let script = generate("N", &canvas);
            for step in canvas.nodes.iter().filter(|node| node.kind != NodeKind::Trigger) {
                assert!(script.contains(&format!("// @node {}\n", step.id)), "{written}: {script}");
            }
            for said in ["ship now", "ship", "hold"] {
                assert_eq!(scripted(&script, said), calls(&canvas, said), "{written}, {said:?}: {script}");
            }
            let applied = saved_over(&script, &canvas);
            assert_eq!(applied.source == "graph", DRAWN.contains(&written), "{written}: {script}");
        }
    }

    #[test]
    fn a_tight_loop_stops() {
        let started = std::time::Instant::now();
        let Err(error) = interpret("while (true) {}".into(), String::new(), HashMap::new()) else {
            panic!("a tight loop should fail");
        };
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "{error}");
        assert!(error.to_string().contains("didn't finish"), "{error}");
    }

    #[test]
    fn a_retry_takes_a_new_request_id_and_keeps_the_failed_one() {
        let canonical = "script:run:3";
        assert_eq!(script_request(canonical, "step-new", false), canonical);
        let retry = script_request(canonical, "step-new", true);
        assert_eq!(retry, "script:run:3:step-new");
        assert_ne!(retry, canonical);
    }

    #[test]
    fn a_stopped_run_stays_closed() {
        assert!(!run_open("stopping"));
        assert!(!run_open("stopped"));
        assert!(!run_open("failed"));
        assert!(!run_open("done"));
        assert!(run_open("running"));
        assert!(run_open("approval"));
    }

    #[test]
    fn one_replay_holds_the_run() {
        let workflows = crate::workflows::Workflows::default();
        assert!(workflows.claim_replay("run"));
        assert!(!workflows.claim_replay("run"));
        workflows.release_replay("run");
        assert!(workflows.claim_replay("run"));
    }

    #[test]
    fn a_catastrophic_match_is_rejected() {
        let started = std::time::Instant::now();
        let Err(error) = interpret("\"aaaaaaaa\".match(/(a+)+$/)".into(), String::new(), HashMap::new()) else {
            panic!("a catastrophic match should fail");
        };
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "{error}");
    }
}
