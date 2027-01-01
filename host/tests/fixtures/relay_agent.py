"""ACP agent for the fallback chain test, run as `relay_agent.py <name>`. While `<name>.limit` exists in its folder,
every prompt edits a file, runs a command that fails, and then fails the way Claude's adapter reports a usage limit;
otherwise it answers "<name> answered", after editing `<name>.txt` while `<name>.work` exists and reporting a
100k-token window while `<name>.window` does. While `<name>.signedout` exists, every prompt fails asking to sign in
(ACP's -32000); while `<name>.revoked` exists, only a process started before it does (it holds the sign-in that file
replaced). While `<name>.refusal` exists, every prompt answers `refusal` with the file's text as
`_meta["codebuddy.ai/errorMessage"]`, the way CodeBuddy's CLI reports an error (an empty file: a plain refusal).
While `<name>.quota` exists, every prompt streams Antigravity's quota notice as text and answers `refusal`.
While `<name>.agy_quota` exists, every prompt streams `agy acp`'s `\n⚠ Individual quota reached... Resets in 3h50m12s.\n`
chunk (the file's text in place of its first sentences, when it has any) and answers `end_turn`; while
`<name>.agy_quota_mid` exists, it edits `a.txt` and streams a progress note first,
then streams `\n⚠ Individual quota reached... Resets in 3h35m26s.\n` and answers `end_turn`; while `<name>.agy_quota_prose`
exists, it streams the same chunk in the middle of a reply discussing the bug and answers `end_turn`.
While `<name>.error.json` exists, prompts return the JSON-RPC error object in that file; one in `<name>.error_once.json`
answers the next prompt alone, before `<name>.stuck` holds the one after.
While `<name>.errored` exists, every prompt ends the way pi-acp (0.0.33, 0.0.34) ends a turn whose model request
failed: `end_turn` with no reply, with pi's error only in the notification Codync's pi extension sends.
While `<name>.toolless` exists, every reply is followed by that extension's notification that pi's MCP support is off.
Sessions load (`<name>-s<n>`) unless `<name>.noload` exists; while `<name>.commands` exists, a new session lists the
agent's `/review` command. While `<name>.models` exists, a session lists the models in it (`configOptions`) and opens on
the first, which it names once more just before it answers a change of model, as OpenCode does when its list changes
meanwhile. It takes any model but `missing` (`session/set_model`); while `<name>.limit.<model>`
exists, a prompt on that model reports that model's own weekly limit used up (Claude's adapter's `_claude/rateLimit`,
the login's other windows with room) and fails with the usage-limit error. Every request goes to
`<name>.jsonl` in its folder. While `<name>.nostart` exists, it quits as it starts, saying it needs signing in.
While `<name>.unreachable` exists, every prompt fails the way Claude's adapter (0.114) reports an API it can't reach:
the network down, or a firewall in the way. While `<name>.authtext` exists, every prompt fails with an internal error
whose text alone says it's about signing in (no ACP code, no category). While `<name>.stuck` exists, a prompt waits for
the Stop, after which the process refuses every prompt as busy, as Kimi Code 2.11.0 may. It answers with the text in
`<name>.says` instead when that is there; `<name>.last` makes its next answer the last before its limit
(`<name>.limit`). While `<name>.held` exists, a prompt waits; once it's gone, it goes as the other files say. One that
answers a prompt while `<name>.hung` exists reads nothing more, until it is killed."""

import json
import os
import sys
import time

STARTED = time.time()
NAME = sys.argv[1]
if os.path.exists(f"{NAME}.nostart"):
    sys.exit("Error: Authentication required")
LIMIT = {
    "code": -32603,
    "message": "Internal error: You've hit your limit · resets 3pm (Asia/Taipei)",
    "data": {"errorKind": "rate_limit"},
}
UNREACHABLE = {
    "code": -32603,
    "message": "Internal error: API Error: Connection refused \u2014 a firewall or proxy may be blocking it (ECONNREFUSED)",
    "data": {"errorKind": "server_error"},
}
BUSY = {
    "code": -32600,
    "message": "Invalid request: another turn is already in progress",
    "data": {"code": "turn.agent_busy"},
}
sessions = 0
model = None
waiting = None
busy = False
WEEK = 7 * 24 * 3600


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def update(sid, update):
    send({"method": "session/update", "params": {"sessionId": sid, "update": update}})


def options():
    if not os.path.exists(f"{NAME}.models"):
        return {}
    with open(f"{NAME}.models", encoding="utf-8") as f:
        models = f.read().split()
    listed = [{"value": m, "name": m} for m in models]
    return {"configOptions": [{"id": "model", "name": "Model", "category": "model", "type": "select",
                               "currentValue": model or models[0], "options": listed}]}


for line in sys.stdin:
    message = json.loads(line)
    method, params = message.get("method"), message.get("params") or {}
    if method == "session/cancel" and waiting is not None:
        send({"id": waiting, "result": {"stopReason": "cancelled"}})
        waiting, busy = None, True
    if "id" not in message or method is None:
        continue
    with open(f"{NAME}.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    if method == "initialize":
        # Both ways to reopen a session, like codex-acp; only `session/resume` is answered, as the host should prefer it.
        capabilities = {"loadSession": True, "sessionCapabilities": {"resume": {}}}
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": capabilities}})
    elif method == "session/new":
        sessions += 1
        send({"id": message["id"], "result": {"sessionId": f"{NAME}-s{sessions}", **options()}})
        if os.path.exists(f"{NAME}.commands"):
            commands = [{"name": "review", "description": "Review the changes"}]
            update(f"{NAME}-s{sessions}", {"sessionUpdate": "available_commands_update", "availableCommands": commands})
    elif method == "session/resume" and os.path.exists(f"{NAME}.noload"):
        send({"id": message["id"], "error": {"code": -32603, "message": "Internal error: session not found"}})
    elif method == "session/resume" or (method == "session/set_model" and params.get("modelId") != "missing"):
        if method == "session/set_model":
            model = params.get("modelId")
        send({"id": message["id"], "result": {}})
    elif method == "session/set_config_option":
        update(params["sessionId"], {"sessionUpdate": "config_option_update", **options()})
        model = params.get("value")
        send({"id": message["id"], "result": options()})
    elif method == "session/prompt":
        sid = params["sessionId"]
        while os.path.exists(f"{NAME}.held"):
            time.sleep(0.02)
        revoked = os.path.exists(f"{NAME}.revoked") and os.path.getmtime(f"{NAME}.revoked") > STARTED
        if busy:
            send({"id": message["id"], "error": BUSY})
        elif os.path.exists(f"{NAME}.error_once.json"):
            with open(f"{NAME}.error_once.json", encoding="utf-8") as f:
                error = json.load(f)
            os.remove(f"{NAME}.error_once.json")
            send({"id": message["id"], "error": error})
        elif os.path.exists(f"{NAME}.stuck"):
            waiting = message["id"]
        elif os.path.exists(f"{NAME}.unreachable"):
            send({"id": message["id"], "error": UNREACHABLE})
        elif os.path.exists(f"{NAME}.authtext"):
            send({"id": message["id"], "error": {"code": -32603, "message": "Internal error: Authentication failed"}})
        elif os.path.exists(f"{NAME}.signedout") or revoked:
            send({"id": message["id"], "error": {"code": -32000, "message": "Authentication required"}})
        elif os.path.exists(f"{NAME}.error.json"):
            with open(f"{NAME}.error.json", encoding="utf-8") as f:
                send({"id": message["id"], "error": json.load(f)})
        elif os.path.exists(f"{NAME}.quota"):
            for text in ["Usage Limit Reached", "\nYou have reached your current quota for this period."]:
                update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})
            send({"id": message["id"], "result": {"stopReason": "refusal"}})
        elif os.path.exists(f"{NAME}.agy_quota"):
            with open(f"{NAME}.agy_quota", encoding="utf-8") as f:
                quota = f.read() or "Individual quota reached. Please upgrade your subscription to increase your limits."
            notice = f"\n\u26a0 {quota} Resets in 3h50m12s.\n"
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": notice}})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
        elif os.path.exists(f"{NAME}.agy_quota_mid"):
            diff = {"type": "diff", "path": "a.txt", "oldText": "", "newText": "wip\n"}
            tool = {"toolCallId": "m1", "title": "Edit a.txt", "kind": "edit", "status": "completed", "content": [diff]}
            update(sid, {"sessionUpdate": "tool_call", **tool})
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "CI checks still running."}})
            notice = "\n\u26a0 Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h35m26s.\n"
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": notice}})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
        elif os.path.exists(f"{NAME}.agy_quota_prose"):
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "The error was:"}})
            notice = "\n\u26a0 Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n"
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": notice}})
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "This reply only quotes it."}})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
        elif os.path.exists(f"{NAME}.refusal"):
            with open(f"{NAME}.refusal", encoding="utf-8") as f:
                error = f.read()
            meta = {"_meta": {"codebuddy.ai/errorMessage": error}} if error else {}
            send({"id": message["id"], "result": {"stopReason": "refusal", **meta}})
        elif os.path.exists(f"{NAME}.errored"):
            update(sid, {"sessionUpdate": "session_info_update", "_meta": {"piAcp": {"queueDepth": 0, "running": True}}})
            error = '[codync: turn failed] 503: {"message":"queued: upstream busy, try again in 60s"}'
            notify = {"_meta": {"piAcp": {"notify": {"level": "error"}}}}
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": error}, **notify})
            update(sid, {"sessionUpdate": "usage_update", "used": 7611, "size": 128000})
            update(sid, {"sessionUpdate": "session_info_update", "_meta": {"piAcp": {"queueDepth": 0, "running": False}}})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
        elif os.path.exists(f"{NAME}.toolless"):
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"{NAME} answered"}})
            notify = {"_meta": {"piAcp": {"notify": {"level": "error"}}}}
            text = {"type": "text", "text": "[codync: tools missing] off"}
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": text, **notify})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
        elif model and os.path.exists(f"{NAME}.limit.{model}"):
            resets = int(time.time()) + WEEK
            windows = {
                "five_hour": {"utilization": 0.1, "resetsAt": resets, "status": "allowed"},
                "seven_day_overage_included": {"utilization": 1.0, "resetsAt": resets, "status": "rejected"},
            }
            rate = {"status": "rejected", "rateLimitType": "seven_day_overage_included", "resetsAt": resets,
                    "unifiedWindows": windows}
            update(sid, {"sessionUpdate": "usage_update", "used": 1000, "size": 100000, "_meta": {"_claude/rateLimit": rate}})
            send({"id": message["id"], "error": LIMIT})
        elif os.path.exists(f"{NAME}.limit_rich"):
            update(sid, {
                "sessionUpdate": "plan",
                "entries": [
                    {"content": "Build MCP card", "status": "completed", "priority": "high"},
                    {"content": "Commit and test", "status": "in_progress", "priority": "high"},
                ],
            })
            diff = {"type": "diff", "path": "src/McpCard.tsx", "oldText": "Failed", "newText": "Failed to connect"}
            update(sid, {"sessionUpdate": "tool_call", "toolCallId": "e1", "title": "Edit src/McpCard.tsx",
                         "kind": "edit", "status": "completed", "content": [diff]})
            heredoc = "cd /repo\ncat > shot.ts <<'E'\nline1\nline2\nE\nnpm run e2e"
            for i in range(2):
                update(sid, {"sessionUpdate": "tool_call", "toolCallId": f"b{i}", "title": heredoc,
                             "kind": "execute", "status": "completed",
                             "rawInput": {"command": heredoc, "description": "Capture MCP screenshot"}})
            commit = 'git commit -m "feat: MCP card\n\nShows the connect error in full."'
            for i, status in enumerate(["failed", "failed", "completed"]):
                update(sid, {"sessionUpdate": "tool_call", "toolCallId": f"g{i}", "title": commit,
                             "kind": "execute", "status": status})
            update(sid, {"sessionUpdate": "agent_message_chunk",
                         "content": {"type": "text", "text": "Finished UI updates; committing next."}})
            update(sid, {"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "cargo test",
                         "kind": "execute", "status": "failed"})
            update(sid, {"sessionUpdate": "agent_message_chunk",
                         "content": {"type": "text", "text": "You've hit your 5-hour limit · resets 3:50am (Asia/Taipei)"}})
            send({"id": message["id"], "error": LIMIT})
        elif os.path.exists(f"{NAME}.limit"):
            diff = {"type": "diff", "path": "a.txt", "oldText": "", "newText": "the edit's own text\n"}
            tool = {"toolCallId": "t1", "title": "Edit a.txt", "kind": "edit", "status": "completed", "content": [diff]}
            update(sid, {"sessionUpdate": "tool_call", **tool})
            test = {"toolCallId": "t2", "title": "npm test", "kind": "execute", "status": "failed"}
            update(sid, {"sessionUpdate": "tool_call", **test})
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Edited a.txt"}})
            send({"id": message["id"], "error": LIMIT})
        else:
            if os.path.exists(f"{NAME}.work"):
                diff = {"type": "diff", "path": f"{NAME}.txt", "oldText": "old\n", "newText": "new\n"}
                tool = {"toolCallId": "w1", "title": f"Edit {NAME}.txt", "kind": "edit", "status": "completed"}
                update(sid, {"sessionUpdate": "tool_call", **tool, "content": [diff]})
            if os.path.exists(f"{NAME}.window"):
                update(sid, {"sessionUpdate": "usage_update", "used": 1000, "size": 100000})
            says = f"{NAME} answered"
            if os.path.exists(f"{NAME}.says"):
                with open(f"{NAME}.says", encoding="utf-8") as f:
                    says = f.read()
            if os.path.exists(f"{NAME}.last"):
                os.rename(f"{NAME}.last", f"{NAME}.limit")
            update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": says}})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
            if os.path.exists(f"{NAME}.hung"):
                time.sleep(1000)
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
