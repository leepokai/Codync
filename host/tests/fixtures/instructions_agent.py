"""ACP fixture recording how a bot's instructions and compactions reach it.

`standard` advertises ACP `systemPrompt`; `reporting` reports compactions with `compaction_update`; `silent` only
shows them in `usage_update`; `grok` requires the status-line negotiation, reports use in a `_x.ai/session_notification`
and its window in model metadata on session answers;
`grok-resume` is the same Grok fixture without load support, so reopening uses `session/resume`;
`grok-full` reopens to a reading already past the rollover trigger; `grok-full-late` sends that reading just after
the reopen response instead of before it;
`listing` lists a `/compress` command (as Qwen Code does), which compacts showing it only in `usage_update`; `quiet`
lists it too but shows nothing of its compaction until the next prompt's usage; `flaky` resumes sessions and fails its
first prompt ever (across restarts), as a rate limit does; `codex` and `claude` answer `initialize` the way those adapters do, so the host asks
them to compact. A prompt containing COMPACT_NOW, or one that is a `/compact` command, compacts; one containing
`USAGE <n>` (optionally `SIZE <m>`) reports that much context in use; `GROK_CONTEXT <n>` reports it as Grok's
session-status snapshot; one containing HOLD ends only once a `release`
file appears in the working directory (and takes it), or exits with its parent (a background job that quotes the chat
never gets one). One containing REJECT_ONCE is refused with a rate-limit error the first time. Control tokens inside
a handoff are conversation it quotes, not commands. Every request is appended to `requests.jsonl` in the working directory.
"""
import json
import os
import re
import sys
import threading
import time

from prompt_tags import strip_tags

mode = sys.argv[1] if len(sys.argv) > 1 else "reporting"
grok_mode = mode in ("grok", "grok-resume", "grok-full", "grok-full-late")
parent = os.getppid()
sessions = 0
compactions = 0


write_lock = threading.RLock()


def send(value):
    with write_lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(session, value):
    send({"method": "session/update", "params": {"sessionId": session, "update": value}})


def grok_status(session, tokens, size=None):
    window = {"context_tokens": tokens}
    if size is not None:
        window["context_window_size"] = size
    send({"method": "_x.ai/session_notification", "params": {"sessionId": session, "update": {
        "sessionUpdate": "session_status", "context_window": window}}})


def new_session_id():
    try:
        with open("session_counter", "r", encoding="utf-8") as saved:
            count = int(saved.read() or "0")
    except FileNotFoundError:
        count = 0
    count += 1
    with open("session_counter", "w", encoding="utf-8") as saved:
        saved.write(str(count))
    return f"s{count}"


def delayed_usage(session, used, size):
    while not os.path.exists("fire_late_usage"):
        if os.getppid() != parent:
            return
        time.sleep(0.05)
    update(session, {"sessionUpdate": "usage_update", "used": used, "size": size})


def compact(session):
    global compactions
    compactions += 1
    cid = f"c{compactions}"
    update(session, {"sessionUpdate": "compaction_update", "compactionId": cid, "status": "in_progress"})
    completed = {"sessionUpdate": "compaction_update", "compactionId": cid, "status": "completed"}
    if mode == "claude":
        completed["summary"] = [{"type": "text", "text": f"Summary {compactions}: the user is planning a trip."}]
    update(session, completed)
    update(session, {"sessionUpdate": "usage_update", "used": 20000, "size": 1000000})


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    params = request.get("params", {})
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    send_status_after = False
    exit_after_response = False
    if method == "initialize":
        if grok_mode and params.get("clientCapabilities", {}).get("_meta", {}).get("x.ai/statusLine") is not True:
            raise SystemExit("grok mode needs the x.ai/statusLine client capability")
        capabilities = {"loadSession": mode in ("claude", "flaky", "resumable", "grok", "grok-full", "grok-full-late"), "sessionCapabilities": {}}
        if grok_mode:
            capabilities["sessionCapabilities"].update({"resume": {}, "close": {}})
        if mode == "standard":
            capabilities["sessionCapabilities"]["systemPrompt"] = {}
        if mode == "claude":
            capabilities["_meta"] = {"claudeCode": {}}
        result = {"protocolVersion": 1, "agentCapabilities": capabilities}
        if mode == "codex":
            result["agentInfo"] = {"name": "codync-codex", "version": "0"}
    elif method in ("session/new", "session/load", "session/resume"):
        if grok_mode and params.get("_meta", {}).get("clientStatusLine") is not True:
            raise SystemExit("grok mode needs the clientStatusLine session capability")
        if method == "session/new":
            sessions += 1
            result = {"sessionId": new_session_id()}
        else:
            result = {}
        if grok_mode:
            result["models"] = {"currentModelId": "grok-4.6", "availableModels": [
                {"modelId": "grok-4.6", "_meta": {"totalContextTokens": 500000}}]}
        if grok_mode and method in ("session/load", "session/resume"):
            # Attaching asks for a fresh transient snapshot. Grok may write it beside the reopen response in either order.
            tokens = 500000 if mode in ("grok-full", "grok-full-late") else 1200
            if mode == "grok-full-late":
                send_status_after = True
            else:
                grok_status(params["sessionId"], tokens, 600000)
    elif method == "session/prompt":
        session = params["sessionId"]
        text = params["prompt"][0]["text"]
        commands = strip_tags(text, "handoff")
        if mode == "flaky" and not os.path.exists("failed"):
            open("failed", "w").close()
            send({"id": request["id"], "error": {"code": -32000, "message": "rate limited"}})
            continue
        if "REJECT_ONCE" in commands and not os.path.exists("rejected"):
            open("rejected", "w").close()
            send({"id": request["id"], "error": {"code": -32000, "message": "rate limited"}})
            continue
        if mode in ("listing", "quiet") and commands.startswith("/compress"):
            if mode == "listing":
                update(session, {"sessionUpdate": "usage_update", "used": 20000, "size": 1000000})
            send({"id": request["id"], "result": {"stopReason": "end_turn"}})
            continue
        if commands.startswith("/compact") or ("COMPACT_NOW" in commands and mode != "silent"):
            compact(session)
            if commands.startswith("/compact"):
                send({"id": request["id"], "result": {"stopReason": "end_turn"}})
                continue
        late_usage = re.search(r"LATE_USAGE (\d+)", commands)
        if late_usage:
            update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ok"}})
            send({"id": request["id"], "result": {"stopReason": "end_turn"}})
            if not os.path.exists("late_usage_done"):
                open("late_usage_done", "w").close()
                size = re.search(r"SIZE (\d+)", commands)
                used = int(late_usage.group(1))
                size = int(size.group(1)) if size else 200000
                if "LATE_USAGE_FILE" in commands:
                    threading.Thread(target=delayed_usage, args=(session, used, size), daemon=True).start()
                else:
                    update(session, {"sessionUpdate": "usage_update", "used": used, "size": size})
            continue
        grok_context = re.search(r"GROK_CONTEXT (\d+)", commands)
        if grok_context:
            grok_status(session, int(grok_context.group(1)))
        usage = re.search(r"(?<!\w)USAGE (\d+)", commands)
        if usage:
            size = re.search(r"SIZE (\d+)", commands)
            update(session, {"sessionUpdate": "usage_update", "used": int(usage.group(1)),
                             "size": int(size.group(1)) if size else 200000})
        exit_after_response = "EXIT_AFTER" in commands
        if "HOLD" in commands:
            while not os.path.exists("release"):
                if os.getppid() != parent:
                    sys.exit()
                time.sleep(0.05)
            os.remove("release")
        update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ok"}})
        result = {"stopReason": "end_turn"}
    else:
        result = {}
    if "id" in request:
        send({"id": request["id"], "result": result})
    if exit_after_response:
        sys.exit()
    if send_status_after:
        grok_status(params["sessionId"], 500000, 600000)
    if method == "session/new" and mode in ("listing", "quiet"):
        update(result["sessionId"], {"sessionUpdate": "available_commands_update", "availableCommands": [
            {"name": "about", "description": "Show version info"},
            {"name": "compress", "description": "Compresses the context by replacing it with a summary"}]})
