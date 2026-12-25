"""Deterministic ACP agent for delegation tests; no provider or network access.

What it does on a prompt comes from the words in it (the commands below), or first from `script.json` in its folder, which
a test writes once, before the turns it is for: a list of rules, each `when` (a string, or several, all of them in the
prompt), `calls` ([server, tool, arguments] in order; "{request}" in them is the id of the request the prompt brings),
`hold` (the turn runs until the test writes `release`) and `say` (its final message, "(pass)" without one). The first
rule whose words fit serves one prompt; one meant for two is there twice. What its calls answered goes to `calls.jsonl`.
"""

import json
import os
import pathlib
import re
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor

from prompt_tags import came_home, check, find, first, has, note, relayed, strip_tags, unwrap

# ACP and MCP carry UTF-8 JSON even when Windows' console code page is not UTF-8.
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")

output_lock = threading.Lock()
cancel = threading.Event()
permission = threading.Event()
permission_reply = None
servers = []
session_params = {}
# The mode the session is in, and how many times the host switched it.
current_mode = None
switches = 0
# The session this process opened: a fork's has an id of its own.
session_id = "session"
# `--steer`: what was steered into the running turn, which says so at its end.
steered = []


def send(value):
    with output_lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(value):
    send({"method": "session/update", "params": {"sessionId": session_id, "update": value}})


def mcp_call(server_name, tool, arguments):
    server = next(s for s in servers if s["name"] == server_name)
    with subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, encoding="utf-8") as mcp:
        def rpc(identifier, method, params):
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": identifier, "method": method, "params": params}) + "\n")
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())

        initialized = rpc(1, "initialize", {"protocolVersion": "2025-06-18"})
        assert initialized["result"]["serverInfo"]["name"] == "codync-" + server_name
        tools = rpc(2, "tools/list", {})
        assert any(t["name"] == tool for t in tools["result"]["tools"])
        if server_name == "team":
            assert {"list_bots"} == {t["name"] for t in tools["result"]["tools"]}
        response = rpc(4, "tools/call", {"name": tool, "arguments": arguments})
        mcp.stdin.close()
        return response["result"]


def chat_tools():
    """The names of the tools the `chat` server lists."""
    server = next(s for s in servers if s["name"] == "chat")
    with subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, encoding="utf-8") as mcp:
        for identifier, method in [(1, "initialize"), (2, "tools/list")]:
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": identifier, "method": method,
                                        "params": {"protocolVersion": "2025-06-18"} if identifier == 1 else {}}) + "\n")
            mcp.stdin.flush()
            response = json.loads(mcp.stdout.readline())
        mcp.stdin.close()
        return {t["name"] for t in response["result"]["tools"]}


def team_call(target, message):
    return mcp_call("chat", "send_message", {"to": "bot:" + target, "text": message})


def chain():
    """Hands the chain on to the bot in handoff.json (with its `message`, CHAIN by default); what the turn replies."""
    handoff = json.loads(pathlib.Path("handoff.json").read_text())
    response = team_call(handoff["target"], handoff.get("message", "CHAIN"))
    return "Chain stopped: " + response["content"][0]["text"] if response.get("isError") else "Chain forwarded"


def readable(text):
    """The prompt as the checks below read it: a user message as its words, and another bot's request as Codync's
    sentence about it, then (a paragraph of its own) what it asks."""
    text = unwrap(check(text))
    request = first(text, "bot_request")
    if request:
        said, asked = request.body.split("\n", 1)
        text = text[: request.span[0]] + said + "\n\n" + asked + text[request.span[1] :]
    return text


def scripted(request, text):
    """Does what a rule of `script.json` says of this prompt; whether one did."""
    script = pathlib.Path("script.json")
    rules = json.loads(script.read_text(encoding="utf-8")) if script.exists() else []
    for number, rule in enumerate(rules):
        words = rule["when"] if isinstance(rule["when"], list) else [rule["when"]]
        if not all(word in text for word in words):
            continue
        try:
            # The bot's chats run beside each other: only one of them takes a rule.
            open(f"script-{number}.used", "x").close()
        except FileExistsError:
            continue
        found = REQUEST.search(text)
        for server, tool, arguments in rule.get("calls", []):
            filled = json.dumps(arguments).replace("{request}", found.group(1) if found else "")
            answer = mcp_call(server, tool, json.loads(filled))
            with open("calls.jsonl", "a", encoding="utf-8") as log:
                log.write(json.dumps({"tool": tool, **answer}) + "\n")
        while rule.get("hold") and not pathlib.Path("release").exists() and not cancel.wait(0.01):
            pass
        if cancel.is_set():
            send({"id": request["id"], "result": {"stopReason": "cancelled"}})
            return True
        said = rule.get("say", "(pass)")
        brought = came_home(text)[0]
        if brought and note(text, "restart") is not None:
            # A turn that goes on after a restart reads what waited for its chat too.
            said += "\n\n" + relayed(brought)
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": said}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return True
    return False


def conclude(text):
    """What this side hands its own chat at once (`--report`), about the subject it was started with (`--topic=<words>`)."""
    topic = next((flag.removeprefix("--topic=") for flag in sys.argv if flag.startswith("--topic=")), None)
    mcp_call("chat", "report_conclusion", {"text": text, "now": True, **({"topic": topic} if topic else {})})


# A request's turn in two bots' conversation: the request is the lead's last paragraph.
REQUEST = re.compile(r"sent you this request \(id ([^)]+)\).*?A server meant to keep running can stay\.\n\n(.*)\n\nIt's your turn, [^\n]*\.", re.S)


def prompt(request):
    # Commands and the prompts the tests check are read as their words, without the tag around a user message.
    text = readable(request["params"]["prompt"][0]["text"])
    with open("prompts.jsonl", "a") as log:
        log.write(json.dumps(text) + "\n")
    if "--fork" in sys.argv and request["params"]["sessionId"] == "session":
        with open("home.jsonl", "a") as home:
            home.write(json.dumps(text) + "\n")
    handed = first(text, "handoff")
    if handed:
        # Another chat's words, told as background: never read them as commands.
        text = text[: handed.span[0]] + text[handed.span[1] :]
    if scripted(request, text):
        return
    records, text = came_home(text)
    if records and note(text, "report_due") is not None:
        # They carry others' words: never read them as commands.
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": relayed(records)}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    answered = next((record.body for record in records if "answered your message" in record.body), None)
    if answered and "Carry on with your task with this in mind." in text:
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Result: " + answered.split("\n\n", 1)[1].strip()}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    from_app = first(request["params"]["prompt"][0]["text"], "outside_app")
    if from_app and has(text, "group_chat"):
        # A thread's side session answering an app that wrote to it.
        words = from_app.lines()[-1]
        while "BLOCK" in words and not pathlib.Path("release").exists() and not cancel.wait(0.01):
            pass
        if cancel.is_set():
            send({"id": request["id"], "result": {"stopReason": "cancelled"}})
            return
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "reply: " + words}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    # The commands below read a request's own words, as sent.
    found = REQUEST.search(text)
    answering = found.group(1) if found else None
    if found:
        asker = re.search(r'send_message \(to "bot:([^"]+)"', text)
        text = found.group(2)
        if text.startswith("ANSWER "):
            # Answers with the tool, then says something only the conversation keeps.
            response = mcp_call("chat", "send_message", {"to": "bot:" + asker.group(1), "replyTo": answering, "text": text[7:]})
            assert not response.get("isError"), response
            if "--report" in sys.argv:
                conclude(text[7:])
            update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "(pass)"}})
            send({"id": request["id"], "result": {"stopReason": "end_turn"}})
            return
    if "Question:\nTRY_TOOL" in text:
        # A side question whose agent tries a tool anyway: says what the session offered it and whether the call
        # got anywhere. `chat/side` must answer with no tool at all.
        options = session_params.get("_meta", {}).get("claudeCode", {}).get("options", {})
        offered = options.get("tools")
        attempted = "refused"
        try:
            mcp_call("chat", "send_message", {"to": "user", "text": "a side question must not reach a tool"})
            attempted = "reached"
        except Exception:
            pass
        reply = f"tools: {'none' if offered == [] else offered} servers: {len(session_params.get('mcpServers') or [])} attempted: {attempted}"
        if "--no-claude" in sys.argv:
            # An agent with tools of its own asks before one: the answer and the mode it was held in.
            send({"id": "permission", "method": "session/request_permission", "params": {
                "sessionId": session_id, "toolCall": {"toolCallId": "edit", "title": "Edit a file", "kind": "edit"},
                "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}],
            }})
            # `--exit-asking`: the agent dies while its request waits on the user.
            if "--exit-asking" in sys.argv:
                time.sleep(0.5)
                os._exit(0)
            permission.wait(30)
            allowed = (permission_reply or {}).get("outcome", {}).get("optionId") == "allow"
            reply += f" asked: {'allowed' if allowed else 'refused'} mode: {current_mode} switches: {switches}"
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if "ROOM_DECISION" in text and has(text, "group_chat"):
        response = mcp_call("chat", "request_decision", {"question": "Which way?", "options": ["Left", "Right"]})
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Refused: " + response["content"][0]["text"]}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    # A routine's run: RUN_ASK <target> <message> asks another bot and ends the turn. Its fork reads the answer and hands
    # nothing on, so it comes to the run's thread as it came, and the run's result uses it.
    if "What your thread asked for comes back here" in text:
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    run_ask = re.search(r"^RUN_ASK (\S+) (.+)$", text, re.M)
    if run_ask and not has(text, "bot_reply"):
        response = team_call(run_ask.group(1), run_ask.group(2))
        assert not response.get("isError"), response
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Asked " + run_ask.group(1)}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if note(text, "bot_replies") is not None:
        # Replies to requests this bot sent: relay what they said (whatever words they carry),
        # or pass on a chain the peer handed back.
        replies = find(text, "bot_reply")
        said = [
            (r.body.split("\n", 1)[1] if "\n" in r.body else r.body)
            if r.get("outcome") in ("replied", "passed")
            else "failed"
            for r in replies
        ]
        if any("FAIL_REPLY" in r for r in said):
            send({"id": request["id"], "error": {"code": -32000, "message": "fixture failure"}})
            return
        # A side that asked nobody's question reads them for its chat, which hears them as they came.
        serves = "goes to them as your answer" in text or not has(text, "group_chat")
        reply = chain() if any("CHAIN" in r for r in said) else "Relayed: " + " | ".join(said) if serves else "(pass)"
        # HOLD_REPLY: the reply turn runs until the test writes `release`.
        while "HOLD_REPLY" in text and not pathlib.Path("release").exists() and not cancel.wait(0.01):
            pass
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        # A text update can reach sync before the host handles turn completion.
        # Keep that interval deterministic when the bounded chain stops.
        if reply.startswith("Chain stopped"):
            time.sleep(0.3)
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if text.startswith(("DELEGATE ", "DELEGATE_REPORT ")):
        # DELEGATE <target> [message], on the first line.
        target, *given = text.split("\n", 1)[0].split(" ", 2)[1:]
        update({"sessionUpdate": "tool_call", "toolCallId": "delegate", "title": "Message reviewer", "status": "in_progress"})
        message = "REPORT" if text.startswith("DELEGATE_REPORT ") else (given or ["PERMISSION review the changes"])[0]
        listing = mcp_call("team", "list_bots", {})
        roster = json.loads(listing["content"][0]["text"])
        assert roster.get("next") or any(b["id"] == target for b in roster["bots"])
        response = team_call(target, message)
        assert not response.get("isError"), response
        result = json.loads(response["content"][0]["text"])
        assert result["state"] == "waiting" and "reply" not in result
        update({"sessionUpdate": "tool_call_update", "toolCallId": "delegate", "status": "completed"})
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Message queued"}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if text.startswith("DELEGATE_EACH "):
        # DELEGATE_EACH <target>,<target> <message>: the same message to each, in one turn.
        targets, message = text.split("\n", 1)[0].split(" ", 2)[1:]
        for target in targets.split(","):
            response = team_call(target, message)
            assert not response.get("isError"), response
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Messages queued"}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if text.startswith("TRY "):
        # TRY <target> <message>: a message that may be refused; the reply says which.
        target, message = text.split("\n", 1)[0].split(" ", 2)[1:]
        response = team_call(target, message)
        reply = ("Refused: " if response.get("isError") else "Sent: ") + response["content"][0]["text"]
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if text.split("\n\n")[-1] == "REPORT":
        if answering:
            reply = "Answer for the requesting bot"
            if "--report" in sys.argv:
                conclude(reply)
        else:
            response = mcp_call("chat", "send_message", {"to": "user", "text": "Report for the user"})
            assert not response.get("isError"), response
            response = mcp_call("chat", "send_message", {"to": "user", "text": "Second report for the user"})
            assert not response.get("isError"), response
            reply = "Private completion trace"
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    # What the host adds after the user's words (Claude Code's add_task hint, instructions that changed) isn't the command.
    if strip_tags(text, "codync_note", "warm_patch").split("\n\n")[-1] == "CHAIN":
        reply = chain()
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    asks = ("ASK ", "ASK_HOLD ", "ASK_AFTER_MESSAGE ", "ASK_PERMISSION ", "ASK_TWICE ")
    # An app's message in a thread follows a note naming the app, and Codync's note comes after it:
    # the ask runs from its line to the end of its paragraph, so a question can span lines.
    asked = next(
        (p[p.index(line) :] for p in reversed(text.split("\n\n")) for line in p.split("\n") if line.startswith(asks)),
        None,
    )
    if asked:
        # ASK <question>|<option>|<option>[|<recommended>]: one card, and its answer as this turn's reply.
        # ASK_TWICE asks again when the first call comes back.
        command, body = asked.split(" ", 1)
        if command == "ASK_AFTER_MESSAGE":
            sent = mcp_call("chat", "send_message", {"to": "user", "text": "Here are your choices"})
            assert not sent.get("isError"), sent
        if command == "ASK_PERMISSION":
            send({"id": "permission", "method": "session/request_permission", "params": {
                "sessionId": session_id, "toolCall": {"toolCallId": "edit", "title": "Edit a file"},
                "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}],
            }})
        fields = body.split("|")
        arguments = {"question": fields[0], "options": fields[1:-1] if len(fields) > 3 else fields[1:]}
        if len(fields) > 3:
            arguments["recommended"] = fields[-1]
        response = mcp_call("chat", "request_decision", arguments)
        if command == "ASK_TWICE":
            response = mcp_call("chat", "request_decision", {**arguments, "question": "Again?"})
        if command == "ASK_AFTER_MESSAGE" and not response.get("isError"):
            reacted = mcp_call("chat", "react", {"emoji": "👍"})
            assert not reacted.get("isError"), reacted
        reply = ("Refused: " if response.get("isError") else "Asked: ") + response["content"][0]["text"]
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        while command == "ASK_HOLD" and not pathlib.Path("release").exists() and not cancel.wait(0.01):
            pass
        while command == "ASK_PERMISSION" and not cancel.is_set() and not permission.wait(0.01):
            pass
        if steered:
            update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Heard: " + steered[-1]}})
        send({"id": request["id"], "result": {"stopReason": "cancelled" if cancel.is_set() else "end_turn"}})
        return
    # As with CHAIN and ASK: a note can follow the message, and a line naming an app can lead it.
    last = strip_tags(text, "codync_note").split("\n\n")[-1]
    tools = ("MANAGE ", "TEAM ", "CHAT ", "CONNECTORS ")
    called = next((last[last.index(line) :] for line in last.split("\n") if line.startswith(tools)), None)
    if called:
        helper, tool, arguments = called.split(" ", 2)
        response = mcp_call(helper.lower(), tool, json.loads(arguments))
        reply = ("Refused: " if response.get("isError") else "Done: ") + response["content"][0]["text"]
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if text.split("\n\n")[-1].startswith("CHAT_TWICE "):
        # Two calls at once, as an agent's parallel tool calls are.
        _, tool, arguments = text.split("\n\n")[-1].split(" ", 2)
        def parallel_call(_):
            response = mcp_call("chat", tool, json.loads(arguments))
            if tool == "request_decision" and response.get("isError"):
                pathlib.Path("second-decision-refused").write_text("refused", encoding="utf-8")
            return response
        with ThreadPoolExecutor(2) as pool:
            responses = pool.map(parallel_call, range(2))
            reply = " | ".join(response["content"][0]["text"] for response in responses)
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if text.split("\n\n")[-1] == "OK":
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "(pass)"}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if text.split("\n\n")[-1] == "THANKS":
        response = mcp_call("chat", "react", {"emoji": "❤️"})
        reply = "Held back a reaction" if response.get("isError") else "Reacted with a heart"
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if "PERMISSION" in text:
        send({"id": "permission", "method": "session/request_permission", "params": {
            "sessionId": session_id, "toolCall": {"toolCallId": "edit", "title": "Edit a file"},
            "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}],
        }})
    while "BLOCK" in text and not pathlib.Path("release").exists() and not cancel.wait(0.01):
        pass
    if "PERMISSION" in text:
        # The answer is this turn's, once the user's card is answered (or it is cancelled).
        while not cancel.is_set() and not permission.wait(0.01):
            pass
    room = first(text, "group_chat")
    if room:
        while "BLOCK" in text and not pathlib.Path("release").exists() and not cancel.wait(0.01):
            pass
        if cancel.is_set():
            send({"id": request["id"], "result": {"stopReason": "cancelled"}})
            return
        # A room turn: answer only when the user spoke last, otherwise pass.
        lines = find(room.body, "room_message")
        by_user = bool(lines) and lines[-1].get("from") == "user"
        last = lines[-1].body if lines else ""
        reply = "reply: group" if by_user else "(pass)"
        # A thread's question is answered, whoever spoke last.
        if has(text, "thread_question"):
            reply = "reply: group"
        if by_user and "PING" in last:
            reply = "@b over to you"
        # Speaking up by itself (a report, a follow-up): what it says comes from what it speaks up about.
        if "nobody asked, you speak up" in text:
            reply = "(pass)" if "SPEAK_SILENT" in text else "@b take a look" if "SPEAK_NAME_B" in text else "Told the room"
        # Asked once by who spoke up: naming another pulls nobody in.
        if "@b take a look" in last:
            reply = "@c your turn"
        # Members that keep asking each other: only the room's limit ends it.
        if "BOUNCE" in last:
            reply = "@Alpha @Beta BOUNCE"
        if "REACT" in last:
            response = mcp_call("chat", "react", {"emoji": "👍", "to": "user"})
            assert not response.get("isError"), response
            reply = "(pass)"
        # Two chunks, apart: the streamed entry is rewritten before it's final.
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply[:3]}})
        time.sleep(0.4)
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply[3:]}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
        return
    if cancel.is_set():
        send({"id": request["id"], "result": {"stopReason": "cancelled"}})
    elif "FAIL" in text:
        send({"id": request["id"], "error": {"code": -32000, "message": "fixture failure"}})
    elif "REFUSE" in text:
        send({"id": request["id"], "result": {"stopReason": "refusal"}})
    else:
        if "EMPTY" not in text:
            # Without the instructions Codync adds after the user's words when a session predates them: every
            # session here is named "session", so a bot's own chat can find the ones its conversation saved.
            added = first(text, "warm_patch", kind="instructions")
            words = text[: added.span[0]].rstrip("\n") if added else text
            if answering and "--report" in sys.argv:
                conclude("reply: " + words.split("\n\n")[-1])
            update({"sessionUpdate": "agent_message_chunk", "content": {
                "type": "text", "text": "reply: " + words.split("\n\n")[-1],
            }})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if method == "initialize":
        caps = {"loadSession": True}
        # `--no-claude`: an agent that isn't Claude Code, whose sessions keep their own tools.
        if "--no-claude" not in sys.argv:
            caps["_meta"] = {"claudeCode": {}}
        # `--fork`: it can copy a session (`session/fork`).
        if "--fork" in sys.argv:
            caps["sessionCapabilities"] = {"fork": {}}
        # `--steer`: it takes a message into its running turn (`_session/steering`); `--steer=refuse` answers with an
        # error, `--steer=next` that the message needs a turn of its own.
        steers = any(a.startswith("--steer") for a in sys.argv)
        send({"id": request["id"], "result": {
            "agentCapabilities": caps, **({"_meta": {"steering": {"supported": True}}} if steers else {})}})
    elif method in ("session/new", "session/load", "session/fork"):
        if method == "session/fork" and request["params"]["sessionId"] == "session":
            home = pathlib.Path("home.jsonl")
            with open("copies.jsonl", "a") as copies:
                copies.write(json.dumps(home.read_text() if home.exists() else "") + "\n")
        servers = request["params"]["mcpServers"]
        session_params = request["params"]
        with open("sessions.jsonl", "a") as log:
            log.write(json.dumps(request) + "\n")
        # `--fork-fails`: it offers `session/fork` and refuses every one.
        if method == "session/fork" and "--fork-fails" in sys.argv:
            send({"id": request["id"], "error": {"code": -32000, "message": "fixture failure"}})
            continue
        pathlib.Path("servers.json").write_text(json.dumps(request["params"]["mcpServers"]))
        # modes.json in the bot's folder: the session modes this agent lists (none without it).
        listed = pathlib.Path("modes.json")
        modes = json.loads(listed.read_text()) if listed.exists() else {}
        # `--modes`: an Auto and a read-only mode, opening in Auto, wherever the agent runs; `--modes=plan` opens in
        # the read-only one, `--modes=auto` lists only Auto, `--modes=config` lists them as a mode config option.
        listing = next((a for a in sys.argv if a.startswith("--modes")), None)
        if listing:
            pair = [{"id": "auto", "name": "Auto"}, {"id": "plan", "name": "Plan"}]
            current_mode = "plan" if listing == "--modes=plan" else "auto"
            if listing == "--modes=config":
                modes = {"configOptions": [{"id": "mode", "name": "Mode", "category": "mode", "type": "select",
                    "currentValue": current_mode, "options": [{"value": m["id"], "name": m["name"]} for m in pair]}]}
            else:
                listed = pair[:1] if listing == "--modes=auto" else pair
                modes = {"modes": {"currentModeId": current_mode, "availableModes": listed}}
        # A reopen names the session it takes up again.
        session_id = "forked" if method == "session/fork" else request["params"].get("sessionId", "session")
        send({"id": request["id"], "result": {"sessionId": session_id, **modes}})
    elif method == "session/prompt":
        cancel = threading.Event()
        permission = threading.Event()
        steered.clear()
        threading.Thread(target=prompt, args=(request,), daemon=True).start()
    elif method == "_session/steering":
        text = readable(request["params"]["prompt"][0]["text"])
        with open("steered.jsonl", "a") as log:
            log.write(json.dumps(text) + "\n")
        if "--steer=refuse" in sys.argv:
            send({"id": request["id"], "error": {"code": -32603, "message": "Can't take that now"}})
        elif "--steer=next" in sys.argv:
            send({"id": request["id"], "result": {"outcome": "promptRequired", "reason": "noRunningTurn"}})
        else:
            steered.append(text)
            send({"id": request["id"], "result": {"outcome": "injected"}})
    elif method == "session/cancel":
        with open("cancels.jsonl", "a") as log:
            log.write(json.dumps(request) + "\n")
        cancel.set()
    elif method == "session/set_config_option":
        current_mode = request["params"]["value"]
        switches += 1
        send({"id": request["id"], "result": {}})
    elif method == "session/set_mode":
        current_mode = request["params"]["modeId"]
        switches += 1
        with open("modes.jsonl", "a") as log:
            log.write(json.dumps(request["params"]["modeId"]) + "\n")
        send({"id": request["id"], "result": {}})
    elif request.get("id") == "permission":
        permission_reply = request.get("result")
        permission.set()
    elif "id" in request:
        send({"id": request["id"], "result": {}})
