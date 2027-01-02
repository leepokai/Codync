# An ACP agent whose turn waits on the test: it notes each start of its process in agent.pid (in its folder), says
# "Started." and finishes only once the file `release` appears there ("... tool" runs a tool call first); "ask" first
# asks a permission and waits for it.
# A turn resumed after a restart (Codync's resume prompt) just says "Resumed.".
# "... bg" starts `sleep 300` in a session of its own (its pid in bg.pid) and ends the turn; once the file `ping`
# appears, the agent asks a permission outside any turn and notes the answer in `pinged`.
# With the file `limit` there, a turn fails after `release` as Claude's adapter reports a usage limit; so does the
# resume. With the file `broken` there, a process exits as soon as it starts.
# "... quota" streams Antigravity's quota notice, waits for `release` and answers `refusal`.
# "... count" streams "1 ", "2 ", … every 20 ms, with a tool call after every 20th, until `release`; then notes how
# many in `counted` and says "Done.".
# "... log" runs two commands that print a long log: one the first half at once and all of it once `release` appears,
# the other, with long arguments, all of it at once and then no more than that it ended.
# "CHAT <tool> <json>" calls that tool of Codync's chat server through its real helper and says "Answer: " with what
# came back, which may wait across a host restart.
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
servers = []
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

def chat_call(tool, arguments):
    server = next(s for s in servers if s["name"] == "chat")
    with subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          env={**os.environ, **{e["name"]: e["value"] for e in server.get("env", [])}},
                          encoding="utf-8") as mcp:
        def rpc(identifier, method, params):
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": identifier, "method": method, "params": params}) + "\n")
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())
        rpc(1, "initialize", {"protocolVersion": "2025-06-18"})
        result = rpc(2, "tools/call", {"name": tool, "arguments": arguments})["result"]
        mcp.stdin.close()
        return result

def limited(rid):
    send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32603,
        "message": "Internal error: You've hit your limit \u00b7 resets 3pm (Asia/Taipei)", "data": {"errorKind": "rate_limit"}}})

def turn(rid, text):
    stop = "end_turn"
    if text.split("\n\n")[-1].startswith("CHAT "):
        _, tool, arguments = text.split("\n\n")[-1].split(" ", 2)
        result = chat_call(tool, json.loads(arguments))
        say(("Refused: " if result.get("isError") else "Answer: ") + result["content"][0]["text"])
    elif "Codync restarted" in text:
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
    elif "agy_quoted" in text:
        say("\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n")
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {
            "sessionUpdate": "tool_call", "toolCallId": "q1", "title": "Check", "kind": "read", "status": "completed"}}})
        say("Finished.")
    elif "agy_quota" in text:
        say("Started.")
        say("\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 3h50m12s.\n")
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {
            "sessionUpdate": "plan", "entries": [{"content": "Waiting for restart", "status": "in_progress"}]}}})
        while not os.path.exists("release"):
            time.sleep(0.05)
    elif text.endswith("count"):
        n = 0
        while not os.path.exists("release"):
            n += 1
            say(f"{n} ")
            if n % 20 == 0:
                send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {
                    "sessionUpdate": "tool_call", "toolCallId": f"c{n}", "title": f"Count {n}", "kind": "read",
                    "status": "completed"}}})
            time.sleep(0.02)
        with open("counted", "w") as f:
            f.write(str(n))
        say("Done.")
    elif text.endswith("log"):
        def step(call, update, status, printed=None, **more):
            if printed:
                more["content"] = [{"type": "content", "content": {"type": "text", "text": printed}}]
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {
                "sessionUpdate": update, "toolCallId": call, "status": status, **more}}})
        log = "".join(f"test {n} ... ok\n" for n in range(2000))
        step("l1", "tool_call", "in_progress", log[:len(log) // 2], title="cargo test", kind="execute")
        step("l2", "tool_call", "in_progress", log, title="mcp__ci__run", kind="other", rawInput={"script": "word " * 200})
        while not os.path.exists("release"):
            time.sleep(0.05)
        step("l1", "tool_call_update", "completed", log + "test result: FAILED")
        step("l2", "tool_call_update", "completed")
        say("Finished.")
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
        servers = m["params"].get("mcpServers") or servers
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
