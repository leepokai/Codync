//! One isolated script realm for a run. The host checks its calls before dispatch.
use super::graph::BotState;
use super::limits::{
    MAX_ERROR_CHARS, MAX_INPUT, MAX_PARALLEL, MAX_SCRIPT_CALLS, MAX_TEXT, SCRIPT_JSON_DEPTH, SCRIPT_RECURSION_LIMIT,
    SCRIPT_STACK_LIMIT,
};
use super::model::{OutputTarget, new_id};
use super::run::{self, Effects, Push};
use super::script_child::{ChildEnd, WorkerCall, WorkerFresh as Fresh, WorkerNote as Note, WorkerReply, WorkerRequest};
use super::store;
use super::{script_journal, script_live};
use crate::hub::Hub;
use crate::remote::push::AlertKind;
use crate::store::{EntryKind, Lane, now_ms};
use anyhow::{Result, bail};
use boa_engine::builtins::promise::PromiseState;
use boa_engine::object::builtins::JsPromise;
use boa_engine::property::Attribute;
use boa_engine::vm::RuntimeLimits;
use boa_engine::{Context, JsError, JsResult, JsValue, NativeFunction, Source, js_string};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

struct Pending {
    pair: boa_engine::builtins::promise::ResolvingFunctions,
    optional: bool,
    timer: bool,
}

#[derive(Default)]
struct Host {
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

pub fn replay(hub: &Hub, run_id: &str) -> Result<()> {
    let claim = ReplayClaim::acquire(hub, run_id);
    let outcome = replay_child(hub, run_id);
    let committed = {
        let _gate = hub.workflows.enter();
        replay_commit(hub, run_id, outcome)
    };
    if !matches!(committed, Ok(Lifetime::Keep)) {
        hub.workflows.children.forget(run_id);
    }
    drop(claim);
    committed.map(|_| ())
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
    Ready(WorkerReply),
}

fn replay_child(hub: &Hub, run_id: &str) -> Result<ReplayBody> {
    let Some(row) = load_run(&hub.store, run_id)? else { return Ok(ReplayBody::Idle) };
    if !run_open(&row.status) {
        return Ok(ReplayBody::Idle);
    }
    let history = script_journal::history(&hub.store, run_id)?;
    let children = super::worker::children(&hub.store, run_id)?;
    let script = if children.is_empty() {
        rewrite(&row.script)?
    } else {
        super::composition::wrap(super::script::format::parts(&row.script)?.1, &children)?
    };
    let interpreted = script_live::advance(hub, run_id, script, row.payload, history).and_then(|host| {
        if host.fresh.iter().any(|f| f.kind == "agent") {
            let declared = super::composition::requests(&row.script, &children)?;
            if host.fresh.iter().any(|f| f.kind == "agent" && !super::worker::declared(&declared, f)) {
                bail!("Choose a bot for this step");
            }
        }
        Ok(host)
    });
    match interpreted {
        Ok(host) => Ok(ReplayBody::Ready(host)),
        Err(error) => {
            if let Some(end) = error.downcast_ref::<ChildEnd>() {
                end.report(hub);
            }
            Ok(ReplayBody::Failed(error.to_string()))
        }
    }
}

enum Lifetime {
    Keep,
    Release,
}

fn replay_commit(hub: &Hub, run_id: &str, outcome: Result<ReplayBody>) -> Result<Lifetime> {
    let body = outcome?;
    let Some(row) = load_run(&hub.store, run_id)? else { return Ok(Lifetime::Release) };
    if !run_open(&row.status) {
        return Ok(Lifetime::Release);
    }
    match body {
        ReplayBody::Idle => Ok(Lifetime::Release),
        ReplayBody::Failed(error) => {
            finish(hub, &row, "failed", Some(&error), None)?;
            hub.emit_workflow(
                json!({"type": "workflow", "change": "run", "workflowId": row.workflow, "runId": run_id}),
            );
            Ok(Lifetime::Release)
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
                "SELECT r.workflow_id, w.title, r.script_text, CASE WHEN EXISTS(SELECT 1 FROM workflow_json_args WHERE run_id=r.id)
                    THEN r.payload ELSE json_object('input',COALESCE(r.payload,'')) END, r.status, COALESCE(r.exec, 'graph'), r.graph_json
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

pub(super) struct Engine {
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
    pub(super) fn start(script: &str, payload: &str, total: Option<i64>) -> Result<Self> {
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
        HOST.with(|host| host.borrow_mut().total = total);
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
            bail!(script_live::DRIFT);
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

    pub(super) fn slice(&mut self, calls: Vec<WorkerCall>) -> Result<WorkerReply> {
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

pub(super) fn answer(engine: &mut Option<Engine>, request: WorkerRequest) -> Result<WorkerReply> {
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

fn one_off(options: Option<&JsValue>, context: &mut Context) -> JsResult<super::executor::Request> {
    let mut request = super::executor::Request::default();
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
    worker: Option<super::executor::Request>,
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

/// The first attempt uses `script:{run}:{index}`. A retry leaves that row in place, so it
/// takes a new id and the failed attempt stays findable.
fn script_request(canonical: &str, step: &str, taken: bool) -> String {
    if taken { format!("{canonical}:{step}") } else { canonical.to_owned() }
}

fn apply(hub: &Hub, run: &RunInfo, host: &WorkerReply) -> Result<Lifetime> {
    let mut effects = Effects { agents: Vec::new(), pushes: Vec::new() };
    let now = now_ms();
    let mut output_error: Option<String> = None;
    for fresh in &host.fresh {
        let step = new_id();
        if fresh.kind == "timer" {
            let due = now.saturating_add(fresh.prompt.parse::<i64>()?);
            hub.store.with_immediate(|tx| {
                tx.execute(
                    "INSERT INTO workflow_timers(id,run_id,call,due,status) VALUES(?1,?2,?3,?4,'running')",
                    params![step, run.id, fresh.index, due],
                )?;
                script_journal::record(tx, &step, fresh, "running")
            })?;
            continue;
        }
        let node = format!("call-{}", fresh.index);
        let actor = if fresh.worker.is_some() { super::worker::actor(&step) } else { fresh.bot.trim().to_owned() };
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
                    actor, truncated, clip(&fresh.label, 80), clip(&fresh.phase, 80), fresh.schema, now
                ],
            )?;
            if let Some(worker) = &fresh.worker {
                if worker.isolation.is_some() && status=="running" {
                    tx.execute("INSERT INTO workflow_worktrees(step_id,run_id) VALUES(?1,?2)",params![step,run.id])?;
                }
                tx.execute("INSERT INTO workflow_workers(step_id,request) VALUES(?1,?2)",params![step,serde_json::to_string(worker)?])?;
            }
            script_journal::record(tx, &step, fresh, status)
        })?;
        if fresh.kind == "agent" && status == "running" {
            effects.agents.push((actor, step.clone()));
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
    if !host.cancelled.is_empty() {
        hub.store.with_immediate(|tx| {
            for index in &host.cancelled {
                tx.execute(
                    "UPDATE workflow_timers SET status='skipped' WHERE run_id=?1 AND call=?2 AND status='running'",
                    params![run.id, index],
                )?;
            }
            Ok(())
        })?;
    }
    replace_notes(hub, &run.id, &host.notes, now)?;
    if let Some(phase) = &host.phase {
        hub.emit_workflow(
            json!({"type": "workflow", "change": "phase", "workflowId": run.workflow, "runId": run.id, "phase": phase}),
        );
    }
    let failed = host.fatal.clone().or(output_error);
    let lifetime = if let Some(status) = waiting(&hub.store, &run.id)? {
        set_status(hub, &run.id, &status)?;
        Lifetime::Keep
    } else if let Some(message) = failed {
        finish(hub, run, "failed", Some(&message), None)?;
        Lifetime::Release
    } else if host.pending {
        // Another step settled while the child ran. Its replay owns the next slice.
        set_status(hub, &run.id, "running")?;
        Lifetime::Keep
    } else {
        finish(hub, run, "done", None, host.output.as_deref())?;
        Lifetime::Release
    };
    run::dispatch_agents(hub, &effects);
    run::dispatch_pushes(hub, &effects);
    hub.emit_workflow(json!({"type": "workflow", "change": "run", "workflowId": run.workflow, "runId": run.id}));
    Ok(lifetime)
}

fn waiting(store: &crate::store::Store, run_id: &str) -> Result<Option<String>> {
    store.with_immediate(|tx| {
        Ok(tx.query_row(
            "SELECT MIN(status) FROM workflow_steps WHERE run_id = ?1 AND status IN ('running','approval')",
            [run_id],
            |r| r.get(0),
        )?)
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
    })?;
    if let Ok(Some(_)) = super::budget::total(&hub.store, &run.id) {
        let outcome = if error == Some("Workflow token budget exhausted") { "exhausted" } else { status };
        let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowBudget, props);
    }
    Ok(())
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

fn rewrite(src: &str) -> Result<String> {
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
    let Ok(check) = validator(&schema) else { return Some("The schema itself can't be read".into()) };
    match serde_json::from_str::<Value>(output) {
        Ok(value) => check.validate(&value).err().map(|error| clip(&error.to_string(), MAX_ERROR_CHARS)),
        Err(error) => Some(format!("It isn't JSON alone ({error})")),
    }
}

use codync_workflow::script::validator;

pub fn start_script(
    hub: &Hub,
    new: &run::NewRun<'_>,
    summary: &Value,
    snapshot: &super::model::Graph,
    json_args: bool,
    total: Option<i64>,
    review: Option<&Value>,
) -> Result<String> {
    let run::NewRun { workflow: id, from, source, payload, scheduled_for, key, home } = *new;
    if let Some(node) = from
        && !snapshot.nodes.iter().any(|n| n.id == node && n.kind == super::model::NodeKind::Trigger)
    {
        bail!("That step is not in this workflow");
    }
    let (plan, remember) = if let Some(body) = review {
        let (plan, binding) = super::worker::authorized(hub, id, summary, body)?;
        (Some(plan), binding)
    } else {
        (super::worker::preflight(hub, id, summary)?, None)
    };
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
        super::results::remember(tx, &run_id, home, summary)?;
        if let Some(binding) = remember {
            tx.execute("INSERT INTO kv(k,v) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v=excluded.v",params![super::worker::key(id),binding])?;
        }
        if let Some(plan) = plan {
            tx.execute("INSERT INTO workflow_run_workers(run_id,plan) VALUES(?1,?2)",params![run_id,plan])?;
        }
        if let Some(total)=total {
            tx.execute("INSERT INTO workflow_budgets(run_id,tokens) VALUES(?1,?2)",params![run_id,total])?;
        }
        if json_args {
            tx.execute("INSERT INTO workflow_json_args(run_id) VALUES(?1)", [&run_id])?;
        }
        Ok(())
    })?;
    Ok(run_id)
}

#[cfg(test)]
mod tests {
    use super::{Engine, WorkerCall, rewrite, run_open, script_request};
    use crate::workflows::model::NodeKind;
    use crate::workflows::script::fixtures::{DRAWN, NOT_DRAWN, canvas, saved, saved_over};
    use crate::workflows::script::generate;
    use codync_workflow::walk::fixtures::calls;

    #[test]
    fn the_lead_gets_notifications_even_without_a_current_definition() {
        crate::analytics::tests::queued(|hub| {
            let lead = serde_json::json!({"id":"lead","name":"Lead","backend":"claude","cwd":"/nowhere","lead":true});
            hub.store.save_bot(&serde_json::from_value(lead).unwrap()).unwrap();
            assert_eq!(super::anchor(hub, &crate::workflows::default_graph()).as_deref(), Some("lead"));
        });
    }

    /// The calls `script` makes when it runs as a script, as `walk::fixtures::calls` writes them.
    fn scripted(script: &str, said: &str) -> Vec<String> {
        let mut made = Vec::new();
        let mut engine = Engine::start(&rewrite(script).unwrap(), r#"{"input":"go"}"#, None).unwrap();
        let mut replies = Vec::new();
        for _ in 0..20 {
            let host = engine.slice(std::mem::take(&mut replies)).unwrap();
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
                if fresh.kind != "output" {
                    replies.push(WorkerCall {
                        index: fresh.index,
                        tokens: 0,
                        status: "done".into(),
                        output: Some(reply),
                        error: None,
                        schema: None,
                    });
                }
            }
        }
        panic!("the script doesn't end: {script}");
    }

    #[test]
    fn a_script_the_canvas_draws_makes_the_same_calls_there() {
        for statements in [
            r#"
  const s = await agent("Sum up.", { bot: "s", required: true });
  const a = await agent(args.input, { bot: "a", required: true });
  if (a.includes("ship")) {
    const b = await agent("Fix it.\n\nInput 1:\n" + a + "\n\nInput 2:\n" + s, { bot: "b", required: true });
    await output({ target: "notify", text: b });
  } else {
    await approval("Drop it?");
    await output({ target: "notify", text: s });
  }"#,
            r#"
  const a = await agent(args.input, { bot: "a", required: true });
  let r;
  if (a === "ship") {
    const b = await agent(a, { bot: "b", required: true });
    r = b;
  } else if (a.trim() === "") {
    const n = await agent("Ask again.", { bot: "n", required: true });
    await output({ target: "notify", text: n });
    r = n;
  } else {
    r = a;
  }
  const x = await agent("Wrap up.\n\n" + r, { bot: "x", required: true });
  if (match(x, "from x")) { await output({ target: "notify", text: x }); }"#,
            r#"
  const tone = "Be brief.";
  let r;
  if (args.input.includes("go")) {
    const a = await agent("Input 1:\n" + args.input + "\n\nInput 2:\n" + tone, { bot: "a", required: true });
    r = a;
  } else {
    r = args.input;
  }
  if (r.includes("ship")) {
    const b = await agent(r, { bot: "b", required: true });
    await approval("Send it?");
    await output({ target: "chat", bot: "b", text: b });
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
            (r#"agent(a, { bot: "b", required: true })"#, "b: ship"),
            (r#"approval("Send it?")"#, "approval: Send it?"),
            (r#"output({ target: "notify", text: a })"#, "notify: ship"),
        ] {
            let applied = saved(&format!(
                r#"const a = await agent(args.input, {{ bot: "a", required: true }}); return {returned};"#
            ));
            assert_eq!(applied.source, "script", "{returned}");
            assert_eq!(scripted(&applied.script, "ship"), ["a: go", made], "{returned}");
        }
    }

    #[test]
    fn a_loop_and_a_catch_run_with_the_names_they_make() {
        let applied = saved(
            r#"
  const replies = [];
  for (const word of ["x", "y"]) { replies.push(await agent(word, { bot: "b", required: true })); }
  for (let i = 0; i < replies.length; i++) { await agent(i + " " + replies[i], { bot: "c", required: true }); }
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
    fn an_invalid_computed_schema_never_dispatches_an_unconstrained_step() {
        let script = r#"export const meta = { name: "Schema" }
            const shape = { type: "nonexistent" };
            await parallel([() => agent("Read", { bot: "a", schema: shape })]);"#;
        let mut engine = Engine::start(&rewrite(script).unwrap(), "{}", None).unwrap();
        let reply = engine.slice(Vec::new()).unwrap();
        assert!(reply.fresh.is_empty());
        assert_eq!(reply.fatal.as_deref(), Some("The step didn't match the expected shape"));
    }

    #[test]
    fn local_schema_references_are_checked_without_external_resolution() {
        let schema = r##"{"$defs":{"score":{"type":"integer","minimum":1}},"oneOf":[{"$ref":"#/$defs/score"},{"type":"null"}]}"##;
        assert!(super::schema_miss(schema, "4").is_none());
        assert!(super::schema_miss(schema, "0").is_some());
        assert!(super::schema_miss(schema, "null").is_none());
        for reference in ["file:///does-not-exist.json", "https://example.invalid/schema"] {
            assert!(super::validator(&serde_json::json!({"$ref":reference})).is_err());
        }
    }

    #[test]
    fn a_long_finite_loop_completes_and_pipeline_stages_keep_the_original_item() {
        let script = r#"export const meta = {name: "Many"}
let n = 0;
for (let i = 0; i < 11000; i++) n++;
const got = await pipeline([4], a => a + 1, (v, item, i) => v + item + i);
return String(n + got[0]);"#;
        let mut engine = Engine::start(&rewrite(script).unwrap(), "", None).unwrap();
        let answer = engine.slice(vec![]).unwrap();
        assert_eq!(answer.output.as_deref(), Some("11009"));
    }

    #[test]
    fn unfinished_promises_are_released_before_the_engine_goes_away() {
        let engine = Engine::start("approval('wait')", "", None).unwrap();
        assert_eq!(super::HOST.with(|host| host.borrow().pending.len()), 1);
        drop(engine);
        assert_eq!(super::HOST.with(|host| host.borrow().pending.len()), 0);
        assert!(Engine::start("approval('wait'); throw 'failed'", "", None).is_err());
        assert_eq!(super::HOST.with(|host| host.borrow().pending.len()), 0);
    }

    #[test]
    fn orchestration_errors_keep_the_translation_key() {
        for (call, expected) in [
            ("await parallel(null)", "This parallel didn't get a list of steps"),
            ("await pipeline(null)", "The pipeline didn't get a list"),
        ] {
            let script = format!("export const meta = {{ name: 'Check' }}\n{call}");
            let mut engine = Engine::start(&rewrite(&script).unwrap(), "", None).unwrap();
            assert_eq!(engine.slice(Vec::new()).unwrap().fatal.as_deref(), Some(expected));
        }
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
    fn ordinary_regexes_and_collections_work_without_access_to_the_clock() {
        let script = r#"(async () => {
            const words = new Set("red red blue".match(/[a-z]+/g));
            const index = new Map([["red", 2]]);
            return [words.size, index.get("red"), typeof Date, typeof Math.random].join(",");
        })()"#;
        let mut engine = Engine::start(script, "", None).unwrap();
        assert_eq!(engine.slice(vec![]).unwrap().output.as_deref(), Some("2,2,undefined,undefined"));
    }

    #[test]
    fn only_a_required_agent_can_be_drawn_as_a_graph_step() {
        for (option, draws) in [("", false), (", required: false", false), (", required: true", true)] {
            let script = format!(
                r#"export const meta = {{name: "Optional"}}
await agent("Read", {{bot: "a"{option}}});"#
            );
            assert_eq!(
                crate::workflows::script::draws(crate::workflows::executor::known_harness, &script).unwrap(),
                draws
            );
        }
    }
}

#[cfg(test)]
mod project_scripts {
    #[test]
    fn the_project_workflows_declare_their_agents_and_children() {
        let mut errors = Vec::new();
        for (name, script, nested) in [
            ("after-code-change", include_str!("../../../.claude/workflows/after-code-change.js"), false),
            ("release-pr", include_str!("../../../.claude/workflows/release-pr.js"), true),
            ("review-issue-pr", include_str!("../../../.claude/workflows/review-issue-pr.js"), true),
        ] {
            let checked = match super::super::script::requests(crate::workflows::executor::known_harness, script) {
                Ok(checked) => checked,
                Err(e) => {
                    errors.push(format!("{name}: {e}"));
                    continue;
                }
            };
            assert_ne!(checked.len(), 0, "{name}");
            assert_eq!(
                super::super::script::children(crate::workflows::executor::known_harness, script)
                    .unwrap()
                    .contains("after-code-change"),
                nested,
                "{name}"
            );
            let body = super::super::script::format::parts(script).unwrap().1;
            let source = crate::workflows::composition::wrap(body, &std::collections::BTreeMap::new()).unwrap();
            let mut engine = crate::workflows::script_run::Engine::start(
                &source,
                r#"{"items":[{"kind":"issue","number":42}],"change":"fixture","ship":false}"#,
                None,
            )
            .unwrap();
            let opening = engine.slice(vec![]).unwrap();
            if let Some(error) = opening.fatal {
                errors.push(format!("{name}: {error:?}"));
                continue;
            }
            let step = opening
                .fresh
                .iter()
                .find(|x| x.kind == "agent")
                .unwrap_or_else(|| panic!("{name}: {:?}", opening.output));
            let (answer, expected) = match name {
                "after-code-change" => (
                    serde_json::json!({"tier":"light","reasons":[],"code":false,"subagents":0,"e2e":{"walk":false}}),
                    "no code changed",
                ),
                "release-pr" => (serde_json::json!({"open_prs":[],"nothing_to_release":true}), "nothing"),
                _ => (
                    serde_json::json!({"items":[{"kind":"issue","number":42,"skip":"already handled"}]}),
                    "already handled",
                ),
            };
            let end = engine
                .slice(vec![crate::workflows::script_child::WorkerCall {
                    tokens: 12,
                    index: step.index,
                    status: "done".into(),
                    output: Some(answer.to_string()),
                    error: None,
                    schema: step.schema.clone(),
                }])
                .unwrap();
            assert_eq!(end.fatal, None, "{name}");
            assert!(end.output.as_deref().is_some_and(|o| o.contains(expected)), "{name}: {:?}", end.output);
        }
        assert_eq!(errors, Vec::<String>::new());
    }
}
