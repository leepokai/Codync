# An ACP agent that logs its PID, says "Started." and waits for the file `release`.
# "... tool" then emits a tool call and waits for `finish_tool` before ending the turn.
# "ask" asks a permission and waits for it.
# A turn resumed after a restart (Codync's resume prompt) just says "Resumed.".
# "... bg" starts `sleep 300` in a session of its own (its pid in bg.pid) and ends the turn; once the file `ping`
# appears, the agent asks a permission outside any turn and notes the answer in `pinged`.
# With the file `limit` there, a turn fails after `release` as Claude's adapter reports a usage limit; so does the
# resume. With the file `broken` there, a process exits as soon as it starts.
# "... quota" streams Antigravity's quota notice, waits for `release` and answers `refusal`.
# Run with the argument "modes", its sessions list Manual and Bypass permissions (opening in Manual) and each mode
# switch is noted in modes.log.
import json, os, subprocess, sys, threading, time

from prompt_tags import check, unwrap

def send(m):
    sys.stdout.write(json.dumps(m) + "\n")
    sys.stdout.flush()

with open("agent.pid", "a") as f:
    f.write(f"{os.getpid()}\n")

# With the file `broken` there, the process exits at once, as an agent that can't start does.
if os.path.exists("broken"):
    sys.exit(1)

sid = "s1"
answers = {}
lock = threading.Lock()

def say(text):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid,
        "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})

def ping():
    while not os.path.exists("ping"):
        time.sleep(0.05)
    ev = threading.Event()
    with lock:
        answers[901] = ev
    send({"jsonrpc": "2.0", "id": 901, "method": "session/request_permission", "params": {"sessionId": sid,
        "toolCall": {"toolCallId": "t3", "title": "Ping", "kind": "execute"},
        "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}})
    ev.wait()
    with open("pinged", "w") as f:
        f.write(json.dumps(ev.answer))

def limited(rid):
    send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32603,
        "message": "Internal error: You've hit your limit \u00b7 resets 3pm (Asia/Taipei)", "data": {"errorKind": "rate_limit"}}})

def turn(rid, text):
    stop = "end_turn"
    if "Codync restarted" in text:
        if os.path.exists("limit"):
            return limited(rid)
        say("Resumed.")
    elif text.endswith("bg"):
        bg = subprocess.Popen(["sleep", "300"], start_new_session=True)
        with open("bg.pid", "w") as f:
            f.write(str(bg.pid))
        threading.Thread(target=ping, daemon=True).start()
        say("In the background.")
    elif text.endswith("ask"):
        ev = threading.Event()
        with lock:
            answers[900] = ev
        send({"jsonrpc": "2.0", "id": 900, "method": "session/request_permission", "params": {"sessionId": sid,
            "toolCall": {"toolCallId": "t1", "title": "Run it", "kind": "execute"},
            "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                        {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}})
        ev.wait()
        say("Answered: " + json.dumps(ev.answer.get("outcome", {})))
    elif text.endswith("quota"):
        say("Usage Limit Reached")
        while not os.path.exists("release"):
            time.sleep(0.05)
        stop = "refusal"
    else:
        say("Started.")
        while not os.path.exists("release"):
            time.sleep(0.05)
        if text.endswith("tool"):
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {
                "sessionUpdate": "tool_call", "toolCallId": "t2", "title": "Check", "kind": "read", "status": "completed"}}})
            while not os.path.exists("finish_tool"):
                time.sleep(0.05)
        if os.path.exists("limit"):
            return limited(rid)
        say("Finished.")
    send({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": stop}})

for line in sys.stdin:
    m = json.loads(line)
    if "method" not in m:
        with lock:
            ev = answers.pop(m["id"], None)
        if ev:
            ev.answer = m.get("result", {})
            ev.set()
        continue
    meth = m["method"]
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif meth in ("session/new", "session/load"):
        result = {"sessionId": sid} if meth == "session/new" else {}
        if "modes" in sys.argv[1:]:
            result["modes"] = {"currentModeId": "default", "availableModes": [
                {"id": "default", "name": "Manual"}, {"id": "bypassPermissions", "name": "Bypass permissions"}]}
        send({"jsonrpc": "2.0", "id": m["id"], "result": result})
    elif meth == "session/set_mode":
        with open("modes.log", "a") as f:
            f.write(m["params"]["modeId"] + "\n")
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
    elif meth == "session/prompt":
        text = unwrap(check("".join(b.get("text", "") for b in m["params"]["prompt"])))
        threading.Thread(target=turn, args=(m["id"], text)).start()
    elif "id" in m:
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
