"""Deterministic ACP agent for the tests of a bot's box: a bot that adds and steers work, and the thread that does it.

In the chat: `ADD title|brief[|hold][|after=<title>][|folder=<path>][|place=<here or worktree>]`, `STEER how|title[|brief, or the title that gives way]`,
`TELL title|words[|now][|reply]` (passes words on to a thread, or with `reply` asks it), `ANSWER title|answer[|for]` (`answer_thread`; `for`: on its card, for the user), `STATUS`, `MESSAGE <bot id>|<request>` (asks another bot),
`RECALL words` (looks back at the first task `recall_task` finds with them: its status, result, thread's steps and, while it works, phase). In a thread, the brief says what it does: `HOLD:<name>`
works until a `release-<name>` file is in its folder, `PERMISSION` asks for an approval (`PERMISSION:<name>`: once
`release-<name>` is there), `ASK` asks the user to
choose, `SHARE` sends a file (`QUOTE`: quoting the chat message that added the task), `ARTIFACT` publishes one,
`NEST` tries what a thread may not, `CHATQ:<question>;` asks its chat (`ask_chat`, its result logged to `ask_chat.jsonl`), `REMEMBER` adds a line to `MEMORY.md` with `edit_memory` and `FORGET` tries to take
one out (both once it is released), `LIVEPLAN` reports an eight-item working plan and updates it once the thread is released
(then works on until `release-<name>again` when the hold was `HOLD:<name>`), `REMOVE` deletes its folder once released (as a project's rules may ask of a
worktree), `TOUCH` writes `made.txt` in its folder, `DETACH:<name>` starts a command in a
session of its own (its pid in `detached.pid`) that writes `detached-done` once `release-<name>` is there, and ends its
turn while that command still runs: asked by the host for its report once that command ended, it reports, or (`AGAIN`
in its brief) answers only "Still waiting for it". `SILENT` ends its turn without a word, then reports when the host
asks for it, or (`MUTE`) says nothing again. `WORKFLOW:<name>` (to a host that asked for
`asyncTasks` in `initialize`, which `initialize.jsonl` logs, of an agent started with `tasks`) starts a workflow the way Claude's adapter reports one and
ends its turn; once `release-<name>` is there the workflow ends and the agent begins a turn by itself that reports
(`AFTER:<seconds>` in the brief: it ends after that long; `GAP:<seconds>`: the agent's own turn begins that long
after the workflow's end, as Claude's does once it has read the notice; `STOP`: the workflow is stopped instead, and no such turn
follows; `LOST`: the same, the workflow lost (gone without an end); `JOIN`: the workflow ends as its
turn does, and the agent's own turn begins before that turn's end and reports after it, failing with `TURNFAILS`). `SERVE:<port>` (to such a host) runs a server on `port` the way Claude's adapter reports a background command. `LOOP` makes the same tool call six
times, `COMMAND` starts a shell command with a long title (`LONG_COMMAND`), which the task shows as what it does.
`CONTEXT:<used>/<size>` reports that much of its context in use (`usage_update`), as Claude's adapter does.
A thread's question (`ask_chat`) the chat answers with `answer_thread` (`Chat: <the question>`) and `(pass)`;
`QUIET` in it: it doesn't answer; `DECIDE`: it tries `request_decision` first (logged to `chat_decision.jsonl`)
and answers that only the user can decide.
The watchdog's turn in the chat answers `Watchdog: <why the task looks stuck>`, or `(pass)` for a task whose title
has `PASS`.

A routine run and another bot's request read the same words in the routine's instruction or the request, and also
`SEND` (a message to the user), `PROGRESS` (saves the routine's progress note), `FOLLOW` (sets a follow-up) and
`PASS` (nothing to tell).

What the chat passes on to a working task's thread is a turn of its own unless it joins the running one: it answers
`Heard <the words>`.

What the user writes to a thread is a turn of its own: it answers `Thread <their words>: <notes>`, where the
notes say whether the session is the one that did the work (`same session`) or a new one told of it (`picked up`),
and the words may hold `HOLD:<name>`, `NEST` and `ASK` as a brief does. Words of no command (an agent on its own hears
the user's alone) answer `reply: <their last line>`, after holding on any `PAUSE:<name>` in them as `HOLD:<name>`
does. It takes any model (`session/set_model`, logged to `models.jsonl`).

Arguments: `as=<name>`: a task's report says `on <name>` (which agent did it). `no-load`: the agent doesn't advertise `session/load`, so a
session can't be picked up again. It always advertises `session/fork`, which no thread may take. `steer`: it takes a message into its running turn (`_session/steering`), and the turn's reply
ends with `joined <the message>`; the bot's question (`tell_thread`'s `reply`) it answers at once with `Answer: <the question>` (`SLOW` in it: after 3 seconds), and
the answer's turn in the chat replies `Answered: <the answer>`. A `no-start` file in its folder: it doesn't start.
A `signedout` file: every prompt fails asking to sign in (ACP's -32000). `thread-signedout` / `thread-limit`: a thread's
turn does its work and then fails, asking to sign in or the way Claude's adapter reports a usage limit. A brief that
says `SIGNIN` does that once: its turn leaves a `sign-in-asked` file and fails asking to sign in, and the message,
sent again, goes through.

In a plan thread, words `PLAN:<step>` run steps in order: `write` asks to edit a file, `ls` and `rm` ask to run
`ls -la` / `rm -rf src` (each answer, the option picked, in its reply), `memory` tries `edit_memory`, `add` tries
`add_task`, `save` saves a plan (`save_plan`), `propose` proposes starting work (`propose_start_work`). Its reply:
`Plan: <notes>`.

`modes`: its sessions list Claude's modes (`default`, `auto`, `bypassPermissions`), opening in `auto`; each switch is
logged to `modes.jsonl` (with whether a turn was running), and in `bypassPermissions` a `PERMISSION` brief asks
nothing (its report says `bypassed`), as Claude Code doesn't.
"""

import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import threading
import time

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")

if pathlib.Path("no-start").exists():
    sys.exit(1)

CAN_LOAD = "no-load" not in sys.argv
CAN_STEER = "steer" in sys.argv
# Like Claude's adapter, it reports its background work to a host that asks (`asyncTasks`).
HAS_TASKS = "tasks" in sys.argv
AGENT = next((arg.removeprefix("as=") for arg in sys.argv if arg.startswith("as=")), None)
HAS_MODES = "modes" in sys.argv
MODES = {"currentModeId": "auto", "availableModes": [
    {"id": "default", "name": "Default"}, {"id": "auto", "name": "Auto"},
    {"id": "bypassPermissions", "name": "Bypass Permissions"},
]}
# Each session's mode (`modes`), and the prompts running now.
modes = {}
running = 0
# What the user's messages steered into the running turn said.
joined = []
SIGNED_OUT = {"code": -32000, "message": "Authentication required"}
LIMIT = {
    "code": -32603,
    "message": "Internal error: You've hit your limit · resets 3pm (Asia/Taipei)",
    "data": {"errorKind": "rate_limit"},
}
LONG_COMMAND = (
    "agentctl wait 3f2a9c1e-7b44-4d1a-9e0f-0a1b2c3d4e5f --until idle --timeout 3600"
    " --workspace /home/example/.codync/bots/0bcd2c28-ac38-4db8-b932-4ec2da5be7a3/workspace"
)
plan_answered = threading.Event()
plan_answers = {}
# What the thread's task left running in the background (`DETACH`), for the host's ask to wait for it.
left = {}
output_lock = threading.Lock()
cancel = threading.Event()
permission = threading.Event()
servers = []
forked = set()
# The host asked for the work it runs in the background (`asyncTasks`).
reports_tasks = False
count = 0
# Prompts this process took so far, which `closed.jsonl` says of each session it closed.
prompted = 0


def send(value):
    with output_lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def log(name, value):
    with open(name, "a", encoding="utf-8") as f:
        f.write(json.dumps(value) + "\n")


def new_session():
    global count
    count += 1
    return f"s{os.getpid()}-{count}"


def chat_tool(tool, arguments):
    return server_tool("chat", tool, arguments)


def server_tool(name, tool, arguments):
    server = next((s for s in servers if s["name"] == name), None)
    if server is None:
        # A thread isn't given that server at all.
        return {"isError": True, "content": [{"type": "text", "text": f"no {name} server"}]}
    with subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, encoding="utf-8") as mcp:
        def rpc(identifier, method, params):
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": identifier, "method": method, "params": params}) + "\n")
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())

        rpc(1, "initialize", {"protocolVersion": "2025-06-18"})
        listed = {t["name"] for t in rpc(2, "tools/list", {})["result"]["tools"]}
        # A thread's chat server leaves out what only the chat may call; the host still refuses a call to it.
        log("listed.jsonl", {"server": name, "tool": tool, "listed": tool in listed})
        response = rpc(3, "tools/call", {"name": tool, "arguments": arguments})
        mcp.stdin.close()
        return response["result"]


def said(response, done):
    return ("Refused: " if response.get("isError") else done) + response["content"][0]["text"]


def task_id(title):
    """The id of the bot's task called `title`."""
    work = json.loads(chat_tool("work_status", {})["content"][0]["text"])["tasks"]
    return next(w["taskId"] for w in work if w["title"] == title)


def relayed(text):
    """What the chat says of the reports in `text`: each task's report, or why it didn't finish. In a group chat the
    reports follow the room's lines, and the turn's closing line follows them."""
    if "\n\nIt's your turn, " in text:
        text = text[text.index("[Codync: your task ") :].split("\n\nIt's your turn, ", 1)[0]
    reports = text.split("\n\n[Codync: task reports, not the user", 1)[0].removeprefix("[Codync: your task ")
    parts = [part.partition("]") for part in reports.split("\n\n[Codync: your task ")]
    # Each names its task's id after its title, for tell_thread: what the chat says leaves it out.
    heads = [re.sub(r'^("[^"]*") \([^)]*\)', r"\1", head) for head, _, _ in parts]
    return "Relayed: " + " | ".join(body.strip() or head for head, (_, _, body) in zip(heads, parts))


def hold(text, word="HOLD"):
    """Works until its `release-<name>` file is there (`<word>:<name>` in `text`), or it is stopped."""
    name = re.search(word + r":(\w+)", text)
    while name and not pathlib.Path("release-" + name.group(1)).exists() and not cancel.wait(0.01):
        pass


def ask():
    return said(chat_tool("request_decision", {"question": "Which?", "options": ["A", "B"]}), "Asked: ")[:90]


def elsewhere(kind, text):
    """A routine run's turn, or one that answers another bot's request: what its words say it does."""
    notes = []
    if "ASK" in text:
        notes.append(ask())
    if "SEND" in text:
        notes.append(said(chat_tool("send_message", {"text": "hi"}), "Sent: ")[:70])
    if "NEST" in text:
        notes.append(said(chat_tool("add_task", {"title": "Inner", "brief": "x"}), "Nested: ")[:60])
    routine = re.search(r"save_progress with id (\S+)", text)
    if "PROGRESS" in text and routine:
        arguments = {"id": routine.group(1), "content": "handled 1"}
        notes.append(said(server_tool("routines", "save_progress", arguments), "Progress: ")[:40])
    if "FOLLOW" in text:
        arguments = {"minutes": 5, "note": "look again"}
        notes.append(said(server_tool("routines", "follow_up", arguments), "Follow-up: ")[:60])
    hold(text)
    return "(pass)" if "PASS" in text else f"{kind} done: " + "; ".join(notes)


def live_plan(session, updated):
    """An eight-item working plan, as an agent reports one (`LIVEPLAN`)."""
    items = [
        "Inspect the thread working pill",
        "Implement the live plan presentation",
        "Verify the live update",
        "Check the folded steps still show the plan",
        "Check a narrow window",
        "Write the documentation",
        "Check the internal scrolling",
        "Verify layout with " + "x" * 120,
    ]
    statuses = ["completed", "in_progress"] + ["pending"] * 6
    if updated:
        statuses[1] = "completed"
        statuses[2] = "in_progress"
    priorities = ["high"] * 3 + ["medium"] * 5
    entries = [{"content": content, "status": status, "priority": priority}
               for content, status, priority in zip(items, statuses, priorities)]
    send({"method": "session/update", "params": {"sessionId": session, "update": {
        "sessionUpdate": "plan", "entries": entries}}})


def work(text, session):
    """A thread's turn on its task."""
    lead, rest = text.split("[Task]", 1)[1].split("\n\n", 1)
    title = lead.split('"')[1]
    brief = rest.split("\n\n[", 1)[0]
    notes = ["next" if lead.startswith(" Next") else "forked" if session in forked else "briefed",
             "saw the chat" if "[The chat you come from, so far]" in text else "no chat"]
    if "set aside" in rest:
        notes.append("again")
    asked = re.search(r"CHATQ:([^;]+);", brief)
    if asked:
        result = chat_tool("ask_chat", {"question": asked.group(1)})
        log("ask_chat.jsonl", result)
        notes.append(said(result, "Chat said: ")[:120])
    if "ASK" in brief:
        notes.append(ask())
    if "SHARE" in brief:
        pathlib.Path("shared.txt").write_text("from a thread", encoding="utf-8")
        quoted = re.search(r"QUOTE:(\S+)", brief)
        arguments = {"path": "shared.txt", **({"reply_to": quoted.group(1)} if quoted else {})}
        notes.append(said(chat_tool("send_file", arguments), "Shared: ")[:60])
    if "ARTIFACT" in brief:
        pathlib.Path("page.html").write_text("<h1>Page</h1>", encoding="utf-8")
        notes.append(said(chat_tool("publish_artifact", {"path": "page.html", "title": "Page"}), "Published: ")[:40])
    if "NEST" in brief:
        notes.append(said(chat_tool("add_task", {"title": "Inner", "brief": "x"}), "Nested: ")[:60])
    if "TOUCH" in brief:
        pathlib.Path("made.txt").write_text("made by a thread", encoding="utf-8")
    detach = re.search(r"DETACH:(\w+)", brief)
    if detach:
        # Like a review or `gh run watch` the agent left running in the background; gives up after a minute.
        wait = f'i=0; while [ ! -e release-{detach.group(1)} ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done'
        started = subprocess.Popen(["/bin/sh", "-c", f"{wait}; echo done > detached-done"], start_new_session=True,
                                   stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        pathlib.Path("detached.pid").write_text(str(started.pid), encoding="utf-8")
        notes.append("started the review, waiting for it to finish")
        left.update(title=title, again="AGAIN" in brief, detached=True)
    workflow = re.search(r"WORKFLOW:(\w+)", brief)
    if workflow and reports_tasks:
        for update in (
            {"sessionUpdate": "tool_call", "toolCallId": "workflow", "title": "Workflow", "kind": "other",
             "status": "completed", "_meta": {"claudeCode": {"toolName": "Workflow"}}},
            {"sessionUpdate": "async_task_spawned", "asyncTaskId": "w1", "name": "after-change", "taskType": "workflow",
             "description": "after-change", "toolCallId": "workflow"},
            {"sessionUpdate": "async_task_progress", "asyncTaskId": "w1", "description": "Review: diff"},
        ):
            send({"method": "session/update", "params": {"sessionId": session, "update": update}})
        if "JOIN" in brief:
            # It ends as this turn does: the agent's own turn begins before this one's end and goes on after it.
            ended = workflow_end(title, "completed", "TURNFAILS" in brief)
            send_updates(session, ended[:2])
            threading.Thread(target=send_updates, args=(session, ended[2:], 0.5), daemon=True).start()
        else:
            after = re.search(r"AFTER:(\d+)", brief)
            gap = re.search(r"GAP:(\d+)", brief)
            state = "lost" if "LOST" in brief else "stopped" if "STOP" in brief else "completed"
            threading.Thread(target=run_workflow, daemon=True, args=(
                session, workflow.group(1), title, state, int(after.group(1)) if after else None,
                int(gap.group(1)) if gap else 0)).start()
        notes.append("started the workflow, waiting for it to finish")
    serve = re.search(r"SERVE:(\d+)", brief)
    if serve and reports_tasks:
        # A dev server Claude runs in the background (`run_in_background`), left listening for the user.
        server = pathlib.Path(__file__).with_name("port_server.py")
        subprocess.Popen([sys.executable, str(server), serve.group(1)], stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        while not listens(int(serve.group(1))):
            time.sleep(0.05)
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "async_task_spawned", "asyncTaskId": "server", "name": "npm run dev", "taskType": "shell"}}})
        notes.append("the dev server runs")
    context = re.search(r"CONTEXT:(\d+)/(\d+)", brief)
    if context:
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "usage_update", "used": int(context.group(1)), "size": int(context.group(2))}}})
    if "LOOP" in brief:
        for n in range(6):
            send({"method": "session/update", "params": {"sessionId": session, "update": {
                "sessionUpdate": "tool_call", "toolCallId": f"loop-{n}", "title": "Read the log", "status": "completed"}}})
    if "COMMAND" in brief:
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "tool_call", "toolCallId": "command", "title": LONG_COMMAND, "kind": "execute",
            "status": "in_progress",
        }}})
    if "PERMISSION" in brief:
        later = re.search(r"PERMISSION:(\w+)", brief)
        if later:
            hold("HOLD:" + later.group(1))
    if "PERMISSION" in brief and modes.get(session) == "bypassPermissions":
        notes.append("bypassed")
    elif "PERMISSION" in brief:
        send({"id": "permission", "method": "session/request_permission", "params": {
            "sessionId": session, "toolCall": {"toolCallId": "edit", "title": "Run the tests"},
            "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}],
        }})
        while not cancel.is_set() and not permission.wait(0.01):
            pass
        notes.append("approved")
    if "LIVEPLAN" in brief:
        live_plan(session, False)
    hold(brief)
    if "LIVEPLAN" in brief:
        live_plan(session, True)
        held = re.search(r"HOLD:(\w+)", brief)
        while held and not pathlib.Path("release-" + held.group(1) + "again").exists() and not cancel.wait(0.01):
            pass
    if "REMEMBER" in brief:
        arguments = {"file": "MEMORY.md", "append": "- Works at night"}
        notes.append(said(server_tool("memory", "edit_memory", arguments), "Remembered: ")[:40])
    if "FORGET" in brief:
        arguments = {"file": "MEMORY.md", "old": "- Has two cats\n", "new": ""}
        notes.append(said(server_tool("memory", "edit_memory", arguments), "Forgot: ")[:60])
    if "REMOVE" in brief:
        # Its process stays in the folder that went, as an agent's does after its shell removes the worktree.
        shutil.rmtree(os.getcwd())
    if joined:
        notes.append("joined " + " + ".join(joined))
    if AGENT:
        notes.append("on " + AGENT)
    if "SILENT" in brief:
        left.update(title=title, silent=True, mute="MUTE" in brief)
        return ""
    return f"Report {title}: " + "; ".join(notes)


def listens(port):
    try:
        socket.create_connection(("127.0.0.1", port), timeout=1).close()
        return True
    except OSError:
        return False


def run_workflow(session, name, title, state, after, gap):
    """The workflow `WORKFLOW:<name>` started: it ends once `release-<name>` is there, or `after` seconds; the
    agent's own turn begins `gap` seconds after its end."""
    ends = time.monotonic() + after if after else None
    while not pathlib.Path("release-" + name).exists() and not (ends and time.monotonic() > ends):
        time.sleep(0.05)
    ended = workflow_end(title, state)
    send_updates(session, ended[:1])
    send_updates(session, ended[1:], gap)


def workflow_end(title, state, fails=False):
    """The workflow's end as `state`, and the agent's own turn that answers it and reports (only after `completed`;
    `fails`: it fails)."""
    updates = [{"sessionUpdate": "async_task_state_update", "asyncTaskId": "w1", "state": state}]
    if state == "completed":
        updates += [
            {"sessionUpdate": "async_task_spawned", "asyncTaskId": "turn-1", "name": "Claude is working",
             "taskType": "turn", "description": 'Dynamic workflow "after-change" completed'},
            {"sessionUpdate": "tool_call", "toolCallId": "merge", "title": "git merge", "kind": "execute",
             "status": "completed"},
            {"sessionUpdate": "agent_message_chunk",
             "content": {"type": "text", "text": f"Report {title}: the workflow passed"}},
            {"sessionUpdate": "async_task_state_update", "asyncTaskId": "turn-1",
             "state": "failed" if fails else "completed"},
        ]
    return updates


def send_updates(session, updates, after=0):
    time.sleep(after)
    for update in updates:
        send({"method": "session/update", "params": {"sessionId": session, "update": update}})


def thread(text):
    """A thread's turn on what the user wrote to its thread."""
    # An outside app's message (MCP) opens with a line naming the app, before its words.
    # A choice on its card quotes the card's question first.
    words = re.findall(r"^\[Codync: message [^\]]+\]\n(?:\[Codync: a message from [^\]]+\]\n)?"
                       r"(?:\[Codync: this replies to [^\n]*\n)?([^\n]*)", text, re.M)
    notes = ["picked up" if "in a session that can't be picked up" in text else "same session"]
    if any("NEST" in word for word in words):
        notes.append(said(chat_tool("add_task", {"title": "Inner", "brief": "x"}), "Nested: ")[:60])
    if any("ASK" in word for word in words):
        notes.append(ask())
    hold(" ".join(words))
    return f"Thread {' + '.join(words)}: " + "; ".join(notes)


ASKED = "[Codync: the bot that gave you this task asks you this"


def answer_asked(session, question):
    """The bot's question, steered into a running turn: one short message, closed by a step, then on with the task.
    `SLOW` in it answers a moment later, long after the bot's call returned."""
    if "SLOW" in question:
        cancel.wait(3)
    for update in ({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Answer: " + question}},
                   {"sessionUpdate": "tool_call", "toolCallId": "after-answer", "title": "Go on", "status": "completed"}):
        send({"method": "session/update", "params": {"sessionId": session, "update": update}})


def chat_answer(text):
    """The chat's turn on its thread's question (`ask_chat`): answers it with `answer_thread`, then passes."""
    task, question = re.search(r"\(([^)]+)\) asks you this, and its task waits[^\n]*\n([^\n]*)", text).groups()
    if "QUIET" in question:
        return "(pass)"
    answer = "Chat: " + question
    if "DECIDE" in question:
        log("chat_decision.jsonl", chat_tool("request_decision", {"question": "Deploy?", "options": ["Yes", "No"]}))
        answer = "Only the user can decide that: ask them"
    log("answer_thread.jsonl", chat_tool("answer_thread", {"thread": task, "answer": answer}))
    return "(pass)"


def settled(text):
    """The host asked for its report (`settling`): what it says, by why it was asked."""
    if "was stopped before it finished" in text:
        return "Report after the stop"
    if "Nothing of yours runs" in text:
        return "Report at the idle stop"
    if "has ended" in text and "The work you ran in the background" in text:
        return "Report after the work ended"
    if left.get("mute"):
        return ""
    if left.get("again"):
        return "Still waiting for it"
    if left.get("silent"):
        return f"Report {left.get('title')}: asked, so here it is"
    return f"Report {left.get('title')}: it finished, all green"


def plan_ask(session, n, kind, title, command=None):
    """Asks permission for a call of `kind`; the option the host picked (or `cancelled`)."""
    plan_answered.clear()
    send({"id": f"plan-perm-{n}", "method": "session/request_permission", "params": {
        "sessionId": session, "toolCall": {"toolCallId": f"plan-{n}", "title": title, "kind": kind,
                                          "rawInput": {"command": command} if command else {}},
        "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "reject", "name": "Reject", "kind": "reject_once"}],
    }})
    while not cancel.is_set() and not plan_answered.wait(0.01):
        pass
    outcome = plan_answers.get(f"plan-perm-{n}", {})
    return outcome.get("optionId") or outcome.get("outcome", "none")


def plan(text, session):
    """A plan thread's turn: the `PLAN:<step>` words in it, in order. The chat it opened from (its instructions) holds
    the `/plan <topic>` message too: those words are the topic's, run once from the brief."""
    notes = []
    for n, step in enumerate(re.findall(r"PLAN:(\w+)", re.sub(r"/plan [^\n]*", "", text))):
        if step == "write":
            notes.append("write " + plan_ask(session, n, "edit", "Write made.txt"))
        elif step == "ls":
            notes.append("ls " + plan_ask(session, n, "execute", "ls -la", "ls -la"))
        elif step == "rm":
            notes.append("rm " + plan_ask(session, n, "execute", "rm -rf src", "rm -rf src"))
        elif step == "memory":
            arguments = {"file": "MEMORY.md", "append": "- Plans at night"}
            notes.append(said(server_tool("memory", "edit_memory", arguments), "Remembered: ")[:50])
        elif step == "add":
            notes.append(said(chat_tool("add_task", {"title": "Inner", "brief": "x"}), "Added: ")[:50])
        elif step == "save":
            notes.append(said(chat_tool("save_plan", {"text": "# Fix the login\n\n1. Read the form"}), "Saved: "))
        elif step == "propose":
            notes.append(said(chat_tool("propose_start_work", {}), "Proposed: "))
        elif step == "ask":
            notes.append(ask())
    return "Plan: " + "; ".join(notes)


def answer(text, session):
    """What this turn replies."""
    if "PLAN:" in text:
        return plan(text, session)
    if "the chat is waiting for your report" in text:
        return settled(text)
    if ASKED in text:
        # An agent that can't take it mid-turn: the question is a turn of its own.
        return "Answer: " + text.split("\n\n" + ASKED, 1)[0].strip().splitlines()[-1]
    if "answered the question you asked it" in text:
        return "Answered: " + re.search(r"answered the question you asked it[^\n]*\n([^\n]*)", text).group(1)
    if "[Codync watchdog]" in text:
        return "(pass)" if "PASS" in text else "Watchdog: " + text.split("looks stuck: ", 1)[1].split(". Look at it", 1)[0]
    if "asks you this, and its task waits" in text:
        return chat_answer(text)
    if "[Codync: your task" in text:
        return relayed(text)
    if "[Codync: your chat passed this on" in text:
        return "Heard " + text.split("\n\n[Codync: your chat passed this on", 1)[0].strip().splitlines()[-1]
    if "in this task's thread" in text:
        return thread(text)
    if "[Task]" in text:
        return work(text, session)
    if "Scheduled routine:" in text:
        return elsewhere("Routine", text)
    if "sent you this request" in text:
        return elsewhere("Request", text)
    command = re.search(r"^(ADD|STEER|TELL|ANSWER|STATUS|MESSAGE|RECALL)\b ?(.*)$", text, re.M)
    if not command:
        # An agent on its own hears the user's words alone, `PAUSE:<name>` in them too.
        hold(text, "PAUSE")
        return "reply: " + text.strip().splitlines()[-1]
    name, rest = command.groups()
    if name == "ADD":
        title, brief, *flags = rest.split("|")
        asked = re.search(r"^\[Codync: message ([^\]]+)\]$", text, re.M)
        if asked:
            brief = brief.replace("QUOTE", "QUOTE:" + asked.group(1))
        arguments = {"title": title, "brief": brief}
        for flag in flags:
            if flag.startswith("after="):
                arguments["after"] = task_id(flag.removeprefix("after="))
            if flag.startswith("folder="):
                arguments["folder"] = flag.removeprefix("folder=")
            if flag.startswith("place="):
                arguments["place"] = flag.removeprefix("place=")
        added = said(chat_tool("add_task", arguments), "Added: ")
        while "hold" in flags and not cancel.wait(0.01):
            pass
        return added
    if name == "MESSAGE":
        target, request = rest.split("|", 1)
        return said(server_tool("team", "message_bot", {"botId": target, "message": request}), "Messaged: ")[:60]
    if name == "STEER":
        how, title, *more = rest.split("|")
        arguments = {"task": task_id(title), "how": how}
        if more and how == "replace":
            arguments["brief"] = more[0]
        elif more:
            arguments["insteadOf"] = task_id(more[0])
        return said(chat_tool("steer_task", arguments), "Steered: ")
    if name == "TELL":
        title, words, *flags = rest.split("|")
        arguments = {"thread": task_id(title), "text": words, "now": "now" in flags, "reply": "reply" in flags}
        return said(chat_tool("tell_thread", arguments), "Told: ")
    if name == "ANSWER":
        title, words, *flags = rest.split("|")
        arguments = {"thread": task_id(title), "answer": words, "forUser": "for" in flags}
        return said(chat_tool("answer_thread", arguments), "Answered thread: ")
    if name == "RECALL":
        found = json.loads(chat_tool("recall_task", {"query": rest})["content"][0]["text"])["tasks"]
        if not found:
            return "Recalled nothing"
        task = json.loads(chat_tool("recall_task", {"task": found[0]["taskId"]})["content"][0]["text"])
        phase = f" | {task['phase']}, next {task['next']}" if "phase" in task else ""
        return f"Recalled {task['title']}: {task['status']} | {task['result']} | {len(task['steps'])} steps{phase}"
    return said(chat_tool("work_status", {}), "Status: ")


def prompt(request):
    global running
    try:
        respond(request)
    finally:
        running -= 1


def respond(request):
    session = request["params"]["sessionId"]
    text = request["params"]["prompt"][0]["text"]
    log("prompts.jsonl", {"session": session, "text": text, "pid": os.getpid()})
    if pathlib.Path("signedout").exists():
        send({"id": request["id"], "error": SIGNED_OUT})
        return
    reply = answer(text, session)
    if cancel.is_set():
        send({"id": request["id"], "result": {"stopReason": "cancelled"}})
        return
    failure = {"thread-signedout": SIGNED_OUT, "thread-limit": LIMIT}
    failed = [error for name, error in failure.items() if "[Task]" in text and pathlib.Path(name).exists()]
    asked = pathlib.Path("sign-in-asked")
    if "[Task]" in text and "SIGNIN" in text and not asked.exists():
        asked.write_text("")
        failed.append(SIGNED_OUT)
    if failed:
        send({"id": request["id"], "error": failed[0]})
        return
    send({"method": "session/update", "params": {"sessionId": session, "update": {
        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}}}})
    send({"id": request["id"], "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    params = message.get("params") or {}
    if method == "initialize":
        asked = params.get("clientCapabilities", {}).get("_meta", {}).get("jetbrains", {}).get("air", {})
        reports_tasks = HAS_TASKS and "asyncTasks" in asked.get("capabilities", [])
        log("initialize.jsonl", {"asyncTasks": "asyncTasks" in asked.get("capabilities", [])})
        initialized = {"protocolVersion": 1, "agentCapabilities": {
            "loadSession": CAN_LOAD, "sessionCapabilities": {"close": {}, "fork": {}}}, "_meta": {}}
        if CAN_STEER:
            initialized["_meta"]["steering"] = {"supported": True}
        if reports_tasks:
            initialized["_meta"]["jetbrains"] = {"air": {"version": 1, "capabilities": ["asyncTasks"]}}
        send({"id": message["id"], "result": initialized})
    elif method in ("session/new", "session/fork", "session/load"):
        servers = params.get("mcpServers", servers)
        session = params["sessionId"] if method == "session/load" else new_session()
        if method == "session/fork":
            forked.add(session)
            log("forks.jsonl", {"from": params["sessionId"], "to": session})
        if method != "session/load":
            log("servers.jsonl", {"session": session, "servers": [s["name"] for s in servers]})
        opened = {} if method == "session/load" else {"sessionId": session}
        if HAS_MODES:
            modes.setdefault(session, MODES["currentModeId"])
            opened["modes"] = {**MODES, "currentModeId": modes[session]}
        send({"id": message["id"], "result": opened})
    elif method == "session/set_mode" and HAS_MODES:
        modes[params["sessionId"]] = params["modeId"]
        log("modes.jsonl", {"session": params["sessionId"], "mode": params["modeId"], "inTurn": running > 0})
        send({"id": message["id"], "result": {}})
    elif method == "session/set_model":
        log("models.jsonl", {"session": params["sessionId"], "model": params["modelId"]})
        send({"id": message["id"], "result": {}})
    elif method == "session/close":
        log("closed.jsonl", {"session": params.get("sessionId"), "prompts": prompted})
        send({"id": message["id"], "result": {}})
    elif method == "session/prompt":
        prompted += 1
        running += 1
        cancel.clear()
        permission.clear()
        joined.clear()
        threading.Thread(target=prompt, args=(message,), daemon=True).start()
    elif method == "_session/steering" and CAN_STEER:
        # The user's words, between Codync's own lines (the message's id before them, a thread's note after).
        text = params["prompt"][0]["text"]
        words = [line for line in text.splitlines() if line and not line.startswith("[Codync:")]
        if ASKED in text:
            threading.Thread(target=answer_asked, args=(params["sessionId"], words[-1]), daemon=True).start()
        else:
            joined.append(words[-1])
        send({"id": message["id"], "result": {"outcome": "injected"}})
    elif method == "session/cancel":
        cancel.set()
    elif message.get("id") == "permission" and method is None:
        permission.set()
    elif str(message.get("id", "")).startswith("plan-perm-") and method is None:
        plan_answers[message["id"]] = message.get("result", {}).get("outcome", {})
        plan_answered.set()
    elif "id" in message and method:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
