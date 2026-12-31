"""ACP agent that begins turns by itself in a bot's chat and reports them as the agent its argument names does: as
Codync's Claude Code adapter to a client that asks (`_meta.codync.ownTurns`), without one; `qwen` as Qwen Code;
`opencode` as OpenCode, whose whole goal is one turn and which only a `session/close` stops between prompts; `kilo` as
Kilo, which says nothing of them and gives its goal up when it is cancelled, also while it waits for `wake`; `dsh` as
DeepSeek Harness, which can miss a cancel between rounds.
Any other argument only makes the command one of its own, as the desktop's fallback spec does.

After each prompt it answers, it waits for the file `wake` in its folder, which holds what the turn says (`pass` ends a
`(pass)`; `slow` says nothing until the host cancels it; `talk` says its message a word at a time; `limit` edits a file
and fails out of usage, `limit goal` on its way to a goal; `ask` asks for a permission before it says a word and says
the answer, `ask first` as Kilo does, before it tells of the call; refused, it says nothing more; `half` says the first
half of its message, and the rest once the file `release` is there; `goal 3` is three turns, each begun as the last one
ends, and `goal` goes on with them until it is cancelled), and begins one: right behind its answer after the prompt
`ask at once`, and in one write with it after `in one write: a | b` (one that says a and one that says b) or
`in one write: goal 3` (the first of the three). A prompt that comes while it goes on towards a goal cuts the turn that
runs short, as in Qwen Code, and is answered before the next begins (Qwen Code itself begins that one some milliseconds
before its answer). It logs each `initialize`, cancel, `wake` and turn it begins to calls.jsonl, and each prompt to
requests.jsonl."""

import contextlib
import itertools
import json
import os
import queue
import re
import sys
import threading
import time

write_lock = threading.Lock()
together = threading.local()  # The lines this thread writes at once.
cancelled = threading.Event()
answers = queue.Queue()
handing_over = threading.Lock()
goes_on = False  # Towards a goal: the thread that does answers the prompts too, for one turn runs at a time.
prompts = []  # Those it has yet to answer.
NAMES = {"qwen": "qwen-code", "opencode": "OpenCode", "kilo": "Kilo", "dsh": "deepseek-harness-acp"}
speaks = next((name for name in sys.argv[1:] if name in NAMES), "codync")
ARMED = {"goal": {"phase": "active", "roundsStarted": 0}, "activation": "armed"}
turns = itertools.count(1)
sources = {}  # Where Qwen Code says that each of its turns comes from.
LIMIT = {"code": -32603, "message": "You've hit your weekly limit", "data": {"errorKind": "rate_limit"}}


def send(value):
    with in_one_write():
        together.lines.append(json.dumps({"jsonrpc": "2.0", **value}) + "\n")


@contextlib.contextmanager
def in_one_write():
    """What is sent in here goes out at once: who reads its first line has the last one too."""
    if getattr(together, "lines", None) is not None:
        yield
        return
    together.lines = []
    try:
        yield
        with write_lock:
            sys.stdout.write("".join(together.lines))
            sys.stdout.flush()
    finally:
        together.lines = None


def update(session, value):
    send({"method": "session/update", "params": {"sessionId": session, "update": value}})


def log(value):
    with open("calls.jsonl", "a", encoding="utf-8") as f:
        f.write(json.dumps(value) + "\n")


def say(session, text):
    update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})


def began(session, kind="turn"):
    turn = f"turn-{next(turns)}"
    log({"began": turn})
    if speaks == "qwen":
        sources[turn] = "goal" if kind == "goal" else "background_notification"
        send({"method": "_qwencode/start_turn",
              "params": {"sessionId": session, "source": sources[turn], "turnId": turn}})
    elif speaks == "opencode":
        goal(session, "active")
    elif speaks == "codync":
        update(session, {"sessionUpdate": "async_task_spawned", "asyncTaskId": turn, "name": "Claude is working",
                         "taskType": kind})
    return turn


def ended(session, turn, state="completed", **more):
    if speaks == "qwen":
        reason = "cancelled" if cancelled.is_set() or prompts else "end_turn"
        send({"method": "_qwencode/end_turn",
              "params": {"sessionId": session, "source": sources[turn], "turnId": turn, "reason": reason}})
    elif speaks == "opencode":
        goal(session, "paused" if cancelled.is_set() else "complete")
    elif speaks == "codync":
        update(session, {"sessionUpdate": "async_task_state_update", "asyncTaskId": turn, "state": state, **more})


def goal(session, status):
    update(session, {"sessionUpdate": "session_info_update", "_meta": {"opencode/goal": {"status": status}}})


def goal_begins(session):
    global goes_on
    cancelled.clear()
    with handing_over:
        goes_on = True
    return began(session, "goal")


def go_on(session, steps, turn):
    for step in range(1, steps + 1):
        say(session, f"step {step}")
        cancelled.wait(0.05)
        over = step == steps or cancelled.is_set()
        with in_one_write():
            if speaks != "opencode" or over:
                ended(session, turn)
            answer_prompts(over)
            if over:
                return
            turn = began(session, "goal")


def answer_prompts(over):
    global goes_on
    with handing_over:
        goes_on = not over
        came = prompts[:]
        prompts.clear()
    for prompt in came:
        answer(prompt)


def answer(prompt):
    if speaks == "dsh" and not cancelled.is_set():
        took = {"type": "content", "content": {"type": "text", "text": json.dumps(ARMED, separators=(",", ":"))}}
        update("s1", {"sessionUpdate": "tool_call", "toolCallId": "g1", "title": "create_goal", "status": "in_progress"})
        update("s1", {"sessionUpdate": "tool_call_update", "toolCallId": "g1", "status": "completed", "content": [took]})
    if speaks == "kilo":
        cancelled.clear()
    asked = json.dumps(prompt["params"]["prompt"])
    behind = re.search(r'in one write: ([^"\\]+)', asked)
    behind = behind[1].split(" | ") if behind else []
    said, turn = "ask" if "ask at once" in asked else "", None
    with in_one_write():
        say("s1", "Started.")
        send({"id": prompt["id"], "result": {"stopReason": "end_turn"}})
        for words in behind:
            if words.startswith("goal"):
                said, turn = words, goal_begins("s1")
            else:
                wake("s1", words)
    threading.Thread(target=wake, args=("s1", said, turn), daemon=True).start()


def wake(session, said, turn=None):
    if not said:
        while not os.path.exists("wake"):
            time.sleep(0.02)
        with open("wake", encoding="utf-8") as f:
            said = f.read()
        os.remove("wake")
        log({"woke": said})
        if speaks == "kilo" and cancelled.is_set() and said.startswith("goal"):
            return None
    if said.startswith("goal"):
        return go_on(session, int(said[4:] or 100_000), turn or goal_begins(session))
    cancelled.clear()
    turn = began(session, "goal" if said == "limit goal" else "turn")
    if said == "slow":
        cancelled.wait(20)
    elif said == "talk":
        for word in range(1, 9):
            say(session, f"word {word} ")
            time.sleep(0.4)
    elif said == "half":
        say(session, "The tests ")
        while not os.path.exists("release"):
            time.sleep(0.02)
        say(session, "passed.")
    elif said.startswith("limit"):
        diff = {"type": "diff", "path": "report.txt", "oldText": "", "newText": "half\n"}
        update(session, {"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Edit report.txt", "kind": "edit",
                         "status": "completed", "content": [diff]})
        return ended(session, turn, "failed", error=LIMIT)
    elif said.startswith("ask"):
        options = [{"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                   {"optionId": "no", "name": "Deny", "kind": "reject_once"}]
        call = {"toolCallId": "t2", "title": "echo step", "kind": "execute", "rawInput": {"command": "echo step"}}
        if said == "ask":
            update(session, {"sessionUpdate": "tool_call", "status": "pending", **call, "title": "bash", "rawInput": {}})
            update(session, {"sessionUpdate": "tool_call_update", "status": "in_progress", **call})
        send({"id": "ask-1", "method": "session/request_permission",
              "params": {"sessionId": session, "toolCall": call, "options": options}})
        if said == "ask first":
            update(session, {"sessionUpdate": "tool_call", "status": "pending", **call})
        chosen = answers.get()["outcome"].get("optionId")
        refused = chosen != "yes"
        update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "t2",
                         "status": "failed" if refused else "completed"})
        if not refused:
            say(session, f"Answered: {chosen}")
    else:
        say(session, "(pass)" if said == "pass" else said)
    ended(session, turn)


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    params = message.get("params", {})
    if method is None and rid == "ask-1":
        answers.put(message["result"])
    if method in ("session/cancel", "session/close"):
        log({method.split("/")[1]: params.get("sessionId")})
        if speaks not in ("opencode", "dsh") or method == "session/close":
            cancelled.set()
    if method is None or rid is None:
        continue
    if method == "initialize":
        log({"asks": params["clientCapabilities"].get("_meta")})
        can = {"loadSession": True, "sessionCapabilities": {"close": {}} if speaks == "opencode" else {}}
        if speaks == "dsh":
            can = {"sessionCapabilities": {"resume": {}, "close": {}}}
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": can,
                                    "agentInfo": {"name": NAMES.get(speaks, "claude"), "version": "2.7.0"}}})
    elif method in ("session/new", "session/load", "session/resume"):
        if method == "session/resume":
            log({"resume": params["sessionId"]})
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        with open("requests.jsonl", "a", encoding="utf-8") as f:
            f.write(json.dumps(message) + "\n")
        with handing_over:
            waits = goes_on
            if waits:
                prompts.append(message)
        if not waits:
            answer(message)
    else:
        send({"id": rid, "result": {}})
