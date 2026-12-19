"""ACP agent that can't load a session but can resume one, like DeepSeek Harness: no `loadSession`, `session/load` is
an unknown method, and resuming a session it's still holding is refused. While the file model.refused is in its folder
it refuses the bot's model. It logs every request to requests.jsonl in its folder."""

import json
import os
import pathlib
import socket
import subprocess
import sys
import threading
import time
import uuid


def listen_for_background_work():
    server = socket.socket()
    for port in range(20_000 + uuid.uuid4().int % 10_000, 32_000):
        try:
            server.bind(("127.0.0.1", port))
        except OSError:
            continue
        server.listen()
        return server
    raise RuntimeError("no available port in the dev server range")


if "background-worker" in sys.argv or "reported-worker" in sys.argv:
    server = listen_for_background_work() if os.name == "nt" and "background-worker" in sys.argv else None
    identity = f"{os.getpid()} {os.getppid()}"
    pathlib.Path("background.ready").write_text(identity, encoding="utf-8")
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if pathlib.Path("background.release").exists():
            sys.exit(0 if identity == f"{os.getpid()} {os.getppid()}" else 1)
        time.sleep(0.02)
    sys.exit(1)

LOAD = "load" in sys.argv
CAN_CLOSE = "without-close" not in sys.argv
agent_listener = listen_for_background_work() if "own-listener" in sys.argv else None
MODELS = {"configOptions": [{"id": "model", "category": "model", "type": "select", "currentValue": "fixture",
                             "options": [{"value": "fixture", "name": "Fixture"}]}]}
MODES = {"modes": {"currentModeId": "default", "availableModes": [
    {"id": "default", "name": "Default"}, {"id": "plan", "name": "Plan"},
]}} if "report-on-mode" in sys.argv else {}

holding = set()
blocked_prompt = None


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def log_request(method, params):
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params, "pid": os.getpid(), "held": sorted(holding),
                              "at": time.monotonic()}) + "\n")


def report_background(session, **update):
    send({"method": "session/update", "params": {"sessionId": session, "update": {"asyncTaskId": "build", **update}}})


def finish_background(child, reporting_session):
    completed = child.wait() == 0
    if completed:
        pathlib.Path("background.finished").write_text("", encoding="utf-8")
    if reporting_session is not None:
        report_background(reporting_session, sessionUpdate="async_task_state_update",
                          state="completed" if completed else "failed")


def start_background(reporting_session=None):
    reported = reporting_session is not None
    child = subprocess.Popen(
        [sys.executable, __file__, "reported-worker" if reported else "background-worker"],
        start_new_session=os.name == "posix" and not reported,
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    ready = pathlib.Path("background.ready")
    deadline = time.monotonic() + 3
    while not ready.exists() and time.monotonic() < deadline:
        time.sleep(0.02)
    if reported:
        report_background(reporting_session, sessionUpdate="async_task_spawned", taskType="shell", name="build")
    threading.Thread(target=finish_background, args=(child, reporting_session), daemon=True).start()


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None or (rid is None and method != "session/cancel"):
        continue
    params = message.get("params", {})
    log_request(method, params)
    if method == "initialize":
        sessions = {} if LOAD else {"resume": {}}
        if CAN_CLOSE:
            sessions["close"] = {}
        capabilities = {"loadSession": LOAD, "sessionCapabilities": sessions}
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": capabilities}})
    elif method == "session/new":
        sid = str(uuid.uuid4())
        holding.add(sid)
        send({"id": rid, "result": {"sessionId": sid, **MODELS, **MODES}})
    elif method == ("session/load" if LOAD else "session/resume"):
        if params["sessionId"] in holding:
            send({"id": rid, "error": {"code": -32602, "message": "session is already active"}})
        else:
            holding.add(params["sessionId"])
            background = pathlib.Path("background.start")
            if background.exists():
                background.unlink()
                start_background()
            reported = pathlib.Path("background.report-on-load")
            if reported.exists():
                reported.unlink()
                target = params["sessionId"]
                other, = holding - {target}
                report_background(target, sessionUpdate="async_task_spawned", taskType="shell", asyncTaskId="history")
                report_background(None, sessionUpdate="async_task_spawned", taskType="shell", asyncTaskId="unscoped")
                start_background(other)
                report_background(other, sessionUpdate="async_task_progress", description="working")
            send({"id": rid, "result": {**MODELS, **MODES}})
    elif method == "session/set_mode" and MODES:
        if os.path.exists("mode.refused"):
            start_background(params["sessionId"])
            send({"id": rid, "error": {"code": -32603, "message": "Fixture rejected the reopen mode"}})
        else:
            send({"id": rid, "result": {}})
    elif method == "session/set_config_option" and os.path.exists("model.refused"):
        send({"id": rid, "error": {"code": -32602, "message": "unknown model option"}})
    elif method == "session/set_config_option":
        send({"id": rid, "result": MODELS})
    elif method == "session/close" and CAN_CLOSE:
        if os.path.exists("close.unanswered"):
            continue
        if os.path.exists("close.refused"):
            send({"id": rid, "error": {"code": -32603, "message": "Fixture rejected the close"}})
            continue
        holding.discard(params["sessionId"])
        send({"id": rid, "result": {}})
    elif method == "session/prompt":
        if "HOLD[resume-stop]" in params["prompt"][0]["text"]:
            blocked_prompt = (rid, params["sessionId"])
            continue
        update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ok"}}
        send({"method": "session/update", "params": {"sessionId": params["sessionId"], "update": update}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
    elif method == "session/cancel":
        if blocked_prompt is not None and blocked_prompt[1] == params["sessionId"]:
            send({"id": blocked_prompt[0], "result": {"stopReason": "cancelled"}})
            blocked_prompt = None
    else:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})

log_request("exit", {})
