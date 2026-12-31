"""Deterministic ACP agent for the tests of a bot's box: a bot that adds and steers work, and the thread that does it.

In the chat: `ADD title|brief[|hold][|after=<title>][|folder=<path>][|place=<here or worktree>]`, `STEER how|title[|the title that gives way]`,
`UPDATE title|words[|<new title>]` (gives a task new words), `TELL title|words` (asks a thread, or tells it something),
`STATUS`, `MESSAGE <bot id>|<request>` (asks another bot),
`RECALL words` (looks back at the first task `recall_task` finds with them: its status, result, thread's steps and, while it works, phase). In a thread, the brief says what it does: `HOLD:<name>`
works until a `release-<name>` file is in its folder (with `FINISH:<name>` beside it, a stop ends the turn only once
`release-<name>` is there, as an agent does that ends a step first), `PERMISSION` asks for an approval (`PERMISSION:<name>`: once
`release-<name>` is there; `PERM_DENY`: it can be refused) and reports it `approved`, `refused` or, answered with no option, `dismissed`, `ASK` asks the user to
choose, `SHARE` sends a file (`QUOTE`: quoting the chat message that added the task), `ARTIFACT` publishes one,
`NEST` tries what a thread may not, `BOTQ:<bot id> <words>;` asks another bot (`send_message`, its result logged to `bot_messages.jsonl`), `CHATQ:<question>;` asks its own bot (`send_message`, its result logged to `own_bot.jsonl`), `REMEMBER` adds a line to `MEMORY.md` with `edit_memory` and `FORGET` tries to take
one out (both once it is released), `HISTORY:<id>,<id>` written to a thread searches its history for "Report", then
from each id (each result logged to `search_history.jsonl`), `REMOVE` deletes its folder once released (as a project's rules may ask of a
worktree), `TOUCH` writes `made.txt` in its folder, `DETACH:<name>` starts a command in a
session of its own (its pid in `detached.pid`) that writes `detached-done` once `release-<name>` is there, and ends its
turn while that command still runs: asked by the host for its report once that command ended, it reports, or (`AGAIN`
in its brief) answers only "Still waiting for it". `WRAP` runs its chat server behind a helper process that leads a
session of its own and keeps it up, as Freehand does (#1288). `SILENT` ends its turn without a word, then reports when the host
asks for it, or (`MUTE`) says nothing again, or (`HANG`) makes a tool call that never ends. `WORKFLOW:<name>` (to a host that asked for
`asyncTasks` in `initialize`, which `initialize.jsonl` logs, of an agent started with `tasks`) starts a workflow the way Claude's adapter reports one and
ends its turn; once `release-<name>` is there the workflow ends and the agent begins a turn by itself that reports
(`AFTER:<seconds>` in the brief: it ends after that long; `GAP:<seconds>`: the agent's own turn begins that long
after the workflow's end, as Claude's does once it has read the notice; `STOP`: the workflow is stopped instead, and no such turn
follows; `LOST`: the same, the workflow lost (gone without an end); `JOIN`: the workflow ends as its
turn does, and the agent's own turn begins before that turn's end and reports after it, failing with `TURNFAILS`; with `TURNLIMIT` and no `JOIN`, the own turn fails out of usage). `SERVE:<port>` (to such a host) runs a server on `port` the way Claude's adapter reports a background command; `SHELL:<name>` reports another background command (`npm test`) that ends once `release-<name>` is there, after which the agent begins a turn by itself that reports (with `STOP`: it is stopped, no such turn follows, and asked by the host what came of it the agent answers `Asked: it was stopped`; `WOKEN:<name>`: that turn goes on until `release-<name>` is there); with `LATE` the server listens only once `release-serve` is there. `LOOP` makes the same tool call six
times, `COMMAND` starts a shell command with a long title (`LONG_COMMAND`), which the task shows as what it does.
`CONTEXT:<used>/<size>` reports that much of its context in use (`usage_update`), as Claude's adapter does.
A thread's question (each `CHATQ:` in a brief, or in the words that joined its turn, once its `HOLD` ends) the bot's side session answers with its reply,
`Chat: <the question>`; `QUIET` in it: it passes, so no answer comes; `DECIDE`: it asks the user
with `request_decision` (logged to `chat_decision.jsonl`), and what they choose is its answer; `HANDOUT:<name>`: it hands out a
task of that name, which holds until `release-<name>`, and answers with its report; `CHANGE`: it changes the thread's task
with `update_task` (logged to `update_task.jsonl`).
A side of a conversation hands its own chat what its turns came to (`report_conclusion`), but not what goes to whoever
asked, nor anything in a turn that goes on after a restart.
The watchdog's turn in the chat answers `Watchdog: <why the task looks stuck>`, or `(pass)` for a task whose title
has `PASS`.

A routine run and another bot's request read the same words in the routine's instruction or the request, and also
`SEND` (a message to the user), `PROGRESS` (saves the routine's progress note), `FOLLOW` (sets a follow-up) and
`PASS` (nothing to tell); a request also `SHELL:<name>`. With `REPORTS:<n>` in a request, each side hands its own chat
`n` lines instead of its replies, also the side that was asked.

What the chat passes on to a working task's thread is a turn of its own unless it joins the running one: it answers
`Heard <the words>`.

What the user writes to a thread is a turn of its own: it answers `Thread <their words>: <notes>`, where the
notes say whether the session is the one that did the work (`same session`) or a new one told of it (`picked up`),
and the words may hold `HOLD:<name>`, `NEST` and `ASK` as a brief does, and `HOOKS`, which writes `.githooks/pre-commit`,
`lefthook.yml` and `made.txt` without asking (each `wrote` or `refused` in its notes). Words of no command (an agent on its own hears
the user's alone), and what an outside app asks a thread, answer `reply: <their last line>`, after holding on any
`PAUSE:<name>` in them as `HOLD:<name>` does. It takes any model (`session/set_model`, logged to `models.jsonl`).

Arguments: `as=<name>`: a task's report says `on <name>` (which agent did it). `no-load`: the agent doesn't advertise `session/load`, so a
session can't be picked up again. `claude`: it says it is Claude's adapter, so it takes the instructions as a system prompt;
each `session/load` is logged to `loads.jsonl`, and `COMPACT` in a thread's message summarizes its context. It advertises `session/fork` (each one logged to `forks.jsonl`) unless run with `no-fork`. `steer`: it takes a message into its running turn (`_session/steering`), and the turn's reply
ends with `joined <the message>`. A `no-start` file in its folder: it doesn't start.
A `signedout` file: every prompt fails asking to sign in (ACP's -32000). `thread-signedout` / `thread-limit`: a thread's
turn does its work and then fails, asking to sign in or the way Claude's adapter reports a usage limit; `chat-limit`:
a chat's prompt fails so at once. A brief that
says `SIGNIN` does that once: its turn leaves a `sign-in-asked` file and fails asking to sign in, and the message,
sent again, goes through.

In a plan thread, words `PLAN:<step>` run steps in order: `write` asks to edit a file, `touch` writes `made.txt` without
asking, `ls` and `rm` ask to run
`ls -la` / `rm -rf src` (each answer, the option picked, in its reply), `memory` tries `edit_memory`, `add` tries
`add_task`, `save` saves a plan (`save_plan`), `propose` proposes starting work (`propose_start_work`). Its reply:
`Plan: <notes>`.

`modes`: its sessions list Claude's modes (`default`, `auto`, `bypassPermissions`), opening in `auto`; each switch is
logged to `modes.jsonl` (with whether a turn was running), and in `bypassPermissions` a `PERMISSION` brief asks
nothing (its report says `bypassed`), as Claude Code doesn't. With `keeps-mode` it refuses another mode while a turn
runs, and a turn stopped to go on in one reports `went on in <mode>`.
"""

import atexit
import hashlib
import xml.etree.ElementTree as ET
import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

from prompt_tags import came_home, check, find, first, has, note, strip_tags

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")

if pathlib.Path("no-start").exists():
    sys.exit(1)

CAN_LOAD = "no-load" not in sys.argv
CAN_STEER = "steer" in sys.argv
CAN_FORK = "no-fork" not in sys.argv
# Like Claude's adapter, it reports its background work to a host that asks (`asyncTasks`).
HAS_TASKS = "tasks" in sys.argv
AGENT = next((arg.removeprefix("as=") for arg in sys.argv if arg.startswith("as=")), None)
HAS_MODES = "modes" in sys.argv
IS_CLAUDE = "claude" in sys.argv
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
# The option picked for the approval it asked for; none when it was dismissed.
picked = {}
servers = []
# The bot this process works for: as the instructions of its thread name it, or else the one whose folder it is in.
own_bot = {"id": pathlib.Path.cwd().parent.name}
# The host asked for the work it runs in the background (`asyncTasks`).
reports_tasks = False
count = 0
# Prompts this process took so far, which `closed.jsonl` says of each session it closed.
prompted = 0


def send(value):
    with output_lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def log(name, value):
    # A plan thread in the OS sandbox can't write its folder: the log goes to a temp folder of its own then.
    try:
        f = open(name, "a", encoding="utf-8")
    except OSError:
        folder = pathlib.Path(tempfile.gettempdir(), "codync-work-agent", hashlib.sha256(os.getcwd().encode()).hexdigest()[:16])
        folder.mkdir(parents=True, exist_ok=True)
        f = open(folder / name, "a", encoding="utf-8")
    with f:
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
    # The server's own variables, as an agent passes them (a sandboxed thread's token is one).
    env = {**os.environ, **{e["name"]: e["value"] for e in server.get("env") or []}}
    with subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, encoding="utf-8", env=env) as mcp:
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
    """What the chat says of the reports in `text`: each task's report (with what the tags inside it say: where its
    worktree is, what the user told its thread), or why it didn't finish."""
    said = []
    for report in find(text, "task_report"):
        head, _, body = re.sub(r"^</?[a-z_]+(?: [^>]*)?>\n?", "", report.body, flags=re.M).partition("\n")
        # Each names its task's id after its title, for `task_id`: what the chat says leaves it out.
        said.append(body.strip() or re.sub(r'^Your task ("[^"]*") \([^)]*\)', r"\1", head))
    return "Relayed: " + " | ".join(said)


def words_of(text):
    """The words a message carries, without Codync's lines around them: a user's or an app's message (whose first line
    names the app), or what a chat passed on (whose last line is Codync's)."""
    message = first(text, "user_message") or first(text, "outside_app")
    if message:
        return message.lines()[1:] if message.attrs.get("name") else message.lines()
    passed = first(text, "passed_on")
    if passed:
        return passed.lines()[:-1]
    return [line for line in text.splitlines() if line]


def hold(text, word="HOLD"):
    """Works until its `release-<name>` file is there (`<word>:<name>` in `text`), or it is stopped."""
    name = re.search(word + r":(\w+)", text)
    while name and not pathlib.Path("release-" + name.group(1)).exists() and not cancel.wait(0.01):
        pass
    finish = re.search(r"FINISH:(\w+)", text)
    while finish and cancel.is_set() and not pathlib.Path("release-" + finish.group(1)).exists():
        time.sleep(0.01)


def ask():
    return said(chat_tool("request_decision", {"question": "Which?", "options": ["A", "B"]}), "Asked: ")[:90]


def elsewhere(kind, text, session):
    """A routine run's turn, or one that answers another bot's request: what its words say it does."""
    notes = start_shell(session, text, kind)
    if "ASK" in text:
        notes.append(ask())
    if "SEND" in text:
        notes.append(said(chat_tool("send_message", {"to": "user", "text": "hi"}), "Sent: ")[:70])
    if "NEST" in text:
        notes.append(said(chat_tool("add_task", {"title": "Inner", "brief": "x"}), "Nested: ")[:60])
    routine = re.search(r"save_progress with id (\S+)", text)
    if "PROGRESS" in text and routine:
        arguments = {"id": routine.group(1), "content": "handled 1"}
        notes.append(said(server_tool("routines", "save_progress", arguments), "Progress: ")[:40])
    if "FOLLOW" in text:
        arguments = {"minutes": 5, "note": "look again"}
        notes.append(said(server_tool("routines", "follow_up", arguments), "Follow-up: ")[:60])
    notes.extend(ask_bot(text))
    hold(text)
    # A word the thread that asked doesn't hold on itself.
    hold(text, "PAUSE")
    return "(pass)" if "PASS" in text else f"{kind} done: " + "; ".join(notes)


def ask_bot(words):
    """`BOTQ:<bot id> <words>;` in a thread's words: asks that bot, whose answer comes later."""
    bot = re.search(r"BOTQ:(\S+) ([^;]+);", words)
    if not bot:
        return []
    result = chat_tool("send_message", {"to": "bot:" + bot.group(1), "text": bot.group(2)})
    log("bot_messages.jsonl", result)
    return [said(result, "Asked bot: ")[:200]]


def ask_own_bot(words):
    """A thread asks the bot whose work it does, at the address its instructions gave it."""
    result = chat_tool("send_message", {"to": "bot:" + own_bot["id"], "text": words})
    log("own_bot.jsonl", result)
    return result


def tell_sibling(thread, words):
    result = chat_tool("send_message", {"to": "thread:" + thread, "text": words})
    log("peer.jsonl", result)
    return said(result, "Sent: ")[:200 if result.get("isError") else 60]


def ask_sibling(words):
    """`PEERQ:<title>;`: asks the working thread listed with that title or app (nothing waits for its answer)."""
    sibling = re.search(r"PEERQ:([^;]+);", words)
    if not sibling:
        return []
    listed = json.loads(chat_tool("work_status", {})["content"][0]["text"])["working"]
    thread = next(line.split(" · ")[0] for line in listed.splitlines() if sibling.group(1) in line)
    return [tell_sibling(thread, "what will you change?")]


def heard_sibling(text):
    """A turn on another thread's message."""
    words = first(text, "thread_message").lines()[-1]
    hold(words)
    if words.startswith("status please"):
        chat_tool("report_conclusion", {"text": "Query history B"})
        return "Heard thread: " + words
    return "Heard thread: " + words


def work(text, session):
    """A thread's turn on its task."""
    task = next(b for b in find(text, "task_brief") if b.get("turn") in ("first", "next"))
    title = task.get("title")
    brief = "\n".join(task.lines()[1:] if task.get("turn") == "next" else task.lines())
    # A thread's session may be a fork of its bot's chat (forks.jsonl says): either way its task starts from its brief.
    notes = ["next" if task.get("turn") == "next" else "briefed",
             "saw the chat" if "[The chat you come from, so far]" in text else "no chat"]
    if note(text, "cut_in") is not None:
        notes.append("again")
    for asked in re.findall(r"CHATQ:([^;]+);", brief):
        result = ask_own_bot(asked)
        notes.append(said(result, "Chat said: ")[:120])
    notes.extend(ask_sibling(brief))
    notes.extend(ask_bot(brief))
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
    if "WRAP" in brief:
        chat = next(s for s in servers if s["name"] == "chat")
        env = {**os.environ, **{e["name"]: e["value"] for e in chat.get("env") or []}}
        helper = [sys.executable, "-c", "import subprocess, sys; subprocess.run(sys.argv[1:])"]
        wrapped = subprocess.Popen([*helper, chat["command"], *chat["args"]], env=env, start_new_session=True,
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8")
        wrapped.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                                        "params": {"protocolVersion": "2025-06-18"}}) + "\n")
        wrapped.stdin.flush()
        wrapped.stdout.readline()
        # Its pipes stay open, so it runs until this agent ends.
        left["wrapped"] = wrapped
    workflow = re.search(r"WORKFLOW:(\w+)", brief)
    if workflow and reports_tasks:
        for update in (
            {"sessionUpdate": "tool_call", "toolCallId": "workflow", "title": "Workflow", "kind": "other",
             "status": "completed", "_meta": {"claudeCode": {"toolName": "Workflow"}}},
            {"sessionUpdate": "async_task_spawned", "asyncTaskId": "w1", "name": "code-change", "taskType": "workflow",
             "description": "code-change", "toolCallId": "workflow"},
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
                int(gap.group(1)) if gap else 0, "TURNLIMIT" in brief)).start()
        notes.append("started the workflow, waiting for it to finish")
    serve = re.search(r"SERVE:(\d+)", brief)
    if serve and reports_tasks:
        # A dev server Claude runs in the background (`run_in_background`), left listening for the user.
        server = pathlib.Path(__file__).with_name("port_server.py")
        def start():
            running = subprocess.Popen([sys.executable, str(server), serve.group(1)], stdin=subprocess.DEVNULL,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            # A stop waits for what it leaves behind.
            atexit.register(running.kill)
        if "LATE" in brief:
            threading.Thread(target=after_release, daemon=True, args=("serve", start)).start()
        else:
            start()
            while not listens(int(serve.group(1))):
                time.sleep(0.05)
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "async_task_spawned", "asyncTaskId": "server", "name": "npm run dev", "taskType": "shell"}}})
        notes.append("the dev server runs")
    notes.extend(start_shell(session, brief, title))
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
    ask_permission(session, brief, notes)
    hold(brief)
    for asked in re.findall(r"CHATQ:([^;]+);", " ".join(joined)):
        ask_own_bot(asked)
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
        left.update(title=title, silent=True, mute="MUTE" in brief, hang="HANG" in brief)
        return ""
    return f"Report {title}: " + "; ".join(notes)


def listens(port):
    try:
        socket.create_connection(("127.0.0.1", port), timeout=1).close()
        return True
    except OSError:
        return False


def run_workflow(session, name, title, state, after, gap, limited):
    """The workflow `WORKFLOW:<name>` started: it ends once `release-<name>` is there, or `after` seconds; the
    agent's own turn begins `gap` seconds after its end."""
    ends = time.monotonic() + after if after else None
    while not pathlib.Path("release-" + name).exists() and not (ends and time.monotonic() > ends):
        time.sleep(0.05)
    ended = workflow_end(title, state, limited, LIMIT_ERROR if limited else None)
    send_updates(session, ended[:1])
    send_updates(session, ended[1:], gap)


def after_release(name, then):
    """Runs `then` once `release-<name>` is there."""
    while not pathlib.Path("release-" + name).exists():
        time.sleep(0.05)
    then()


def start_shell(session, words, title):
    """`SHELL:<name>` in `words`: starts that command in the background, for what is called `title`."""
    shell = re.search(r"SHELL:(\w+)", words)
    if not shell or not reports_tasks:
        return []
    send_updates(session, [
        {"sessionUpdate": "async_task_spawned", "asyncTaskId": "shell", "name": "npm test", "taskType": "shell"}])
    threading.Thread(target=run_shell, daemon=True, args=(session, shell.group(1), title, words)).start()
    return ["the tests run"]


def run_shell(session, name, title, brief):
    """The command `SHELL:<name>` started, detached as Claude Code runs one: it ends once `release-<name>` is there,
    and the agent's own turn reports, after holding on any `WOKEN:<name>` in `brief`; with `STOP` there it is stopped
    instead, and no such turn follows."""
    # Gives up after a few minutes, so a test that never releases it leaves no loop behind.
    wait = f'i=0; while [ ! -e release-{name} ] && [ $i -lt 2400 ]; do sleep 0.05; i=$((i+1)); done'
    if os.name == "nt":  # It has no `/bin/sh`, and no test there looks at the command's process.
        after_release(name, lambda: None)
    else:
        subprocess.Popen(["/bin/sh", "-c", wait], start_new_session=True, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).wait()
    if "STOP" in brief:
        send_updates(session, [{"sessionUpdate": "async_task_state_update", "asyncTaskId": "shell", "state": "stopped"}])
        return
    send_updates(session, [
        {"sessionUpdate": "async_task_state_update", "asyncTaskId": "shell", "state": "completed"},
        {"sessionUpdate": "async_task_spawned", "asyncTaskId": "turn-2", "name": "Claude is working",
         "taskType": "turn", "description": 'Background command "npm test" completed'},
    ])
    hold(brief, "WOKEN")
    send_updates(session, [
        {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"Report {title}: the tests passed"}},
        {"sessionUpdate": "async_task_state_update", "asyncTaskId": "turn-2", "state": "completed"},
    ])


LIMIT_ERROR = {"code": -32603, "message": "You've hit your weekly limit", "data": {"errorKind": "rate_limit"}}


def workflow_end(title, state, fails=False, error=None):
    """The workflow's end as `state`, and the agent's own turn that answers it and reports (only after `completed`;
    `fails`: it fails)."""
    updates = [{"sessionUpdate": "async_task_state_update", "asyncTaskId": "w1", "state": state}]
    if state == "completed":
        updates += [
            {"sessionUpdate": "async_task_spawned", "asyncTaskId": "turn-1", "name": "Claude is working",
             "taskType": "turn", "description": 'Dynamic workflow "code-change" completed'},
            {"sessionUpdate": "tool_call", "toolCallId": "merge", "title": "git merge", "kind": "execute",
             "status": "completed"},
            {"sessionUpdate": "agent_message_chunk",
             "content": {"type": "text", "text": f"Report {title}: the workflow passed"}},
            {"sessionUpdate": "async_task_state_update", "asyncTaskId": "turn-1",
             "state": "failed" if fails else "completed", **({"error": error} if error else {})},
        ]
    return updates


def send_updates(session, updates, after=0):
    time.sleep(after)
    for update in updates:
        send({"method": "session/update", "params": {"sessionId": session, "update": update}})


def ask_permission(session, text, notes):
    if "PERMISSION" in text and modes.get(session) == "bypassPermissions":
        notes.append("bypassed")
    elif "PERMISSION" in text:
        options = [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}]
        if "PERM_ALWAYS" in text:
            options.append({"optionId": "always", "name": "Always allow", "kind": "allow_always"})
        if "PERM_DENY" in text:
            options.append({"optionId": "deny", "name": "Deny", "kind": "reject_once"})
        send({"id": "permission", "method": "session/request_permission", "params": {
            "sessionId": session, "toolCall": {"toolCallId": "edit", "title": "Run the tests"},
            "options": options,
        }})
        while not cancel.is_set() and not permission.wait(0.01):
            pass
        option = picked.get("option")
        notes.append("refused" if option == "deny" else "approved" if option else "dismissed")


def hooks():
    """Writes what git runs or reads later outside the sandbox, without asking: only the OS sandbox stops it."""
    notes = []
    for path in (".githooks/pre-commit", "lefthook.yml", "made.txt"):
        try:
            pathlib.Path(path).parent.mkdir(parents=True, exist_ok=True)
            pathlib.Path(path).write_text("echo ran\n", encoding="utf-8")
            notes.append(f"{path} wrote")
        except OSError:
            notes.append(f"{path} refused")
    return notes


def thread(text, session):
    """A thread's turn on what the user wrote to its thread."""
    # An outside app's message (MCP) opens with a line naming the app, before its words.
    # A choice on its card quotes the card's question first.
    messages = find(text, "user_message") + find(text, "outside_app")
    words = [next(iter(m.lines()[1:] if m.get("name") else m.lines()), "") for m in messages]
    joined_words = " ".join(words)
    notes = ["picked up" if "in a session that can't be picked up" in text else "same session"]
    if any("NEST" in word for word in words):
        notes.append(said(chat_tool("add_task", {"title": "Inner", "brief": "x"}), "Nested: ")[:60])
    if "LOCAL_BUBBLE" in joined_words:
        result = chat_tool("send_message", {"to": "user", "text": "Only here"})
        assert not result.get("isError"), result
    notes.extend(ask_bot(joined_words))
    notes.extend(ask_sibling(joined_words))
    asked = re.search(r"CHATQ:([^;]+);", joined_words)
    if asked:
        notes.append(said(ask_own_bot(asked.group(1)), "Chat said: ")[:120])
    relayed = first(text, "passed_on")
    if relayed:
        notes.append("Heard " + relayed.lines()[0])
    history = re.search(r"HISTORY:(\S+),(\S+)", joined_words)
    if history:
        for arguments in ({"query": "Report"}, {"from": history.group(1)}, {"from": history.group(2)}):
            log("search_history.jsonl", {"arguments": arguments, "result": server_tool("memory", "search_history", arguments)})
        notes.append("searched")
    if any("ASK" in word for word in words):
        notes.append(ask())
    if any("HOOKS" in word for word in words):
        notes.extend(hooks())
    if any("COMPACT" in word for word in words):
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "compaction_update", "compactionId": "c1", "status": "completed"}}})
    ask_permission(session, joined_words, notes)
    hold(joined_words)
    if joined:
        notes.append("joined " + " + ".join(joined))
    return f"Thread {' + '.join(words)}: " + "; ".join(notes)


def chat_answer(text):
    """The bot's side session's turn on its thread's question: its reply is the answer."""
    question = first(text, "thread_question").lines()[1]
    if "QUIET" in question:
        return "(pass)"
    hold(question, "PAUSE")
    if cancel.is_set():
        return ""
    if "DECIDE" in question:
        log("chat_decision.jsonl", chat_tool("request_decision", {"question": "Deploy?", "options": ["Yes", "No"]}))
        return "The user is asked"
    handed = re.search(r"HANDOUT:(\w+)", question)
    if handed:
        chat_tool("add_task", {"title": handed.group(1), "brief": "HOLD:" + handed.group(1)})
        return "Under way"
    if "CHANGE" in question:
        task = first(text, "thread_question").get("task")
        log("update_task.jsonl", chat_tool("update_task", {"task": task, "text": "use the other cache"}))
        return "Your task says it now"
    return "Chat: " + question


def settled(text, session):
    """The host asked for its report (`settling`): what it says, by why it was asked."""
    if left.get("hang"):
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "tool_call", "toolCallId": "hang", "title": "Wait for ever", "status": "in_progress"}}})
        cancel.wait()
        return ""
    if "was stopped before it finished" in text:
        return "Report after the stop"
    if "Nothing of yours runs" in text:
        return "Report at the idle stop"
    if "no answer is coming" in text:
        return "Report without an answer"
    if "has ended" in text and "The work you ran in the background" in text:
        return "Report after the work ended"
    if "has a server listening" in text:
        return "Report beside its server"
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
        elif step == "touch":
            # Writes without asking, as an agent whose tools run on their own would: only the OS sandbox stops it.
            try:
                pathlib.Path("made.txt").write_text("made", encoding="utf-8")
                notes.append("touch wrote")
            except OSError:
                notes.append("touch refused")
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


def heard(record):
    """What a thread says of `record`: an answer that comes as it came is "heard", what its fork handed on said again."""
    return ("Heard bot: " if record.get("as_it_came") else "") + " ".join(record.body.split("\n"))


def answer(text, session):
    """What this turn replies."""
    records, text = came_home(text)
    woken = "Carry on with your task with this in mind." in text  # A thread's, `THREAD_WOKEN` in team::conclusion.
    if note(text, "new_mode") is not None:
        return f"Went on in {modes[session]}"
    if records and (woken or note(text, "report_due") is not None):
        # They carry others' words: never read them as commands, but for `AWAIT:<name>`, on which a thread's turn holds.
        # The chat says what came of it.
        if woken:
            hold(text + "".join(record.body for record in records), "AWAIT")
        return "\n\n".join(heard(record) if woken else record.body for record in records)
    if "PLAN:" in text:
        return plan(text, session)
    if "the chat is waiting for your report" in text:
        return settled(text, session)
    if "What you ran in the background here has ended" in text:
        return "Asked: it was stopped"
    if has(text, "watchdog"):
        return "(pass)" if "PASS" in text else "Watchdog: " + text.split("looks stuck: ", 1)[1].split(".", 1)[0]
    if has(text, "thread_question"):
        return chat_answer(text)
    if "goes to them as your answer" in text and has(text, "user_message"):
        # What the user chose on a card it put up for what it was asked.
        return "The user chose " + words_of(text)[-1]
    if note(text, "task_reports") is not None:
        if any(r.attrs.get("title", "").startswith("Review approval ") for r in find(text, "task_report")):
            ask_permission(session, "PERMISSION", [])
        return relayed(text)
    if has(text, "thread_message"):
        return heard_sibling(text)
    if has(text, "bot_reply") and "Heard thread: status please" in text:
        return "Fork answered once"
    if has(text, "bot_reply") and "AWAIT:sideanswer" in text:
        hold(text, "AWAIT")
        return "Heard bot: sideanswer"
    if "What your thread asked for comes back here" in text:
        thread_sides.add(session)
    if session in thread_sides and note(text, "bot_replies") is not None and "goes to them as your answer" not in text:
        # A thread's fork has nothing to add: its thread gets the answers as they came.
        return "(pass)"
    if has(text, "bot_reply") and note(text, "bot_replies") is None:
        # `AWAIT:<name>` in the answer: the turn on it works until released.
        hold(text, "AWAIT")
        return "Heard bot: " + " ".join(first(text, "bot_reply").lines())
    # A waiting task's first turn carries what was passed on to it after its brief: that turn is the task's.
    if has(text, "passed_on") and not (has(text, "task_brief", turn="first") or has(text, "task_brief", turn="next")):
        # `AWAIT:<name>` in the words: the turn on them works until released.
        hold(text, "AWAIT")
        return "Heard " + words_of(text)[-1]
    if note(text, "in_thread") is not None:
        return thread(text, session)
    if has(text, "task_brief"):
        return work(text, session)
    if has(text, "routine"):
        return elsewhere("Routine", text, session)
    if has(text, "bot_request"):
        # What was said there before may hold other requests' words.
        return elsewhere("Request", first(text, "bot_request").body, session)
    if has(text, "outside_app"):
        # A side session answering an app that wrote to its thread.
        words = words_of(text)[-1]
        hold(words, "PAUSE")
        return "reply: " + words
    command = re.search(r"^(ADD|STEER|UPDATE|TELL|STATUS|MESSAGE|RECALL)\b ?(.*)$", text, re.M)
    if not command:
        # An agent on its own hears the user's words alone, `PAUSE:<name>` in them too.
        hold(text, "PAUSE")
        # A tag's own lines (Codync's `<codync_note>` around a resume) aren't words.
        words = [line for line in text.strip().splitlines() if not re.fullmatch(r"</?[a-z_]+( [^>]*)?>", line)]
        return "reply: " + words[-1]
    name, rest = command.groups()
    if name == "ADD":
        title, brief, *flags = rest.split("|")
        asked = first(text, "user_message")
        if asked:
            brief = brief.replace("QUOTE", "QUOTE:" + asked.get("id"))
        arguments = {"title": title, "brief": brief}
        for flag in flags:
            if flag.startswith("after="):
                arguments["after"] = task_id(flag.removeprefix("after="))
            if flag.startswith("folder="):
                arguments["folder"] = flag.removeprefix("folder=")
            if flag.startswith("worktreeName="):
                arguments["worktreeName"] = flag.removeprefix("worktreeName=")
            if flag.startswith("place="):
                arguments["place"] = flag.removeprefix("place=")
        added = said(chat_tool("add_task", arguments), "Added: ")
        while "hold" in flags and not cancel.wait(0.01):
            pass
        return added
    if name == "MESSAGE":
        target, request = rest.split("|", 1)
        return said(chat_tool("send_message", {"to": "bot:" + target, "text": request}), "Messaged: ")[:60]
    if name == "STEER":
        how, title, *more = rest.split("|")
        arguments = {"task": task_id(title), "how": how}
        if more:
            arguments["insteadOf"] = task_id(more[0])
        return said(chat_tool("steer_task", arguments), "Steered: ")
    if name == "TELL":
        title, words = rest.split("|")
        return said(chat_tool("send_message", {"to": "thread:" + task_id(title), "text": words}), "Told: ")
    if name == "UPDATE":
        title, words, *renamed = rest.split("|")
        arguments = {"task": task_id(title), "text": words}
        if renamed:
            arguments["title"] = renamed[0]
        return said(chat_tool("update_task", arguments), "Updated: ")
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


# The sessions of conversations' sides, each from the turn that told it how to hand something on. Every round has sessions
# of its own.
sides = set()
# Those of them that talk for a thread.
thread_sides = set()


def hand_on(text, session, reply):
    """A side of a conversation hands its own chat what this turn came to, unless that goes to whoever asked. Only this
    turn's words: what the ones before it handed on is the host's to bring along."""
    if "with report_conclusion" in text:
        sides.add(session)
    # A turn whose words say so (`AWAIT:sideanswer`) hands on nothing, nor does one that goes on after a restart; one asked
    # for its status did already.
    quiet = not reply or reply == "(pass)" or reply.startswith("Heard thread: status please")
    if session not in sides or quiet or "AWAIT:sideanswer" in text or note(text, "restart") is not None:
        return
    # A record, a message shown again and a report may quote an earlier question's words.
    lines = re.search(r"REPORTS:(\d+)", strip_tags(text, "record", "group_chat", "task_report"))
    asked = has(text, "bot_request") or has(text, "thread_question") or "goes to them as your answer" in text
    if lines:
        reply = "\n\n".join(f"Report line {i + 1}: nothing blocks the release." for i in range(int(lines.group(1))))
    elif asked:
        return
    chat_tool("report_conclusion", {"text": reply, "topic": "Review", "now": True})


def respond(request):
    session = request["params"]["sessionId"]
    text = check(request["params"]["prompt"][0]["text"])
    log("prompts.jsonl", {"session": session, "text": text, "pid": os.getpid()})
    named = re.search(r"ask that bot with send_message to bot:(\S+)", text)
    if named:
        own_bot["id"] = named.group(1)
    if pathlib.Path("signedout").exists():
        send({"id": request["id"], "error": SIGNED_OUT})
        return
    briefed = has(text, "task_brief")
    if pathlib.Path("chat-limit").exists() and not briefed:
        send({"id": request["id"], "error": LIMIT})
        return
    reply = answer(text, session)
    hand_on(text, session, reply)
    if cancel.is_set():
        send({"id": request["id"], "result": {"stopReason": "cancelled"}})
        return
    failure = {"thread-signedout": SIGNED_OUT, "thread-limit": LIMIT}
    failed = [error for name, error in failure.items() if briefed and pathlib.Path(name).exists()]
    asked = pathlib.Path("sign-in-asked")
    if briefed and "SIGNIN" in text and not asked.exists():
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
            "loadSession": CAN_LOAD,
            "sessionCapabilities": {"close": {}, **({"fork": {}} if CAN_FORK else {})}}, "_meta": {}}
        if CAN_STEER:
            initialized["_meta"]["steering"] = {"supported": True}
        if IS_CLAUDE:
            initialized["agentCapabilities"]["_meta"] = {"claudeCode": {}}
        if reports_tasks:
            initialized["_meta"]["jetbrains"] = {"air": {"version": 1, "capabilities": ["asyncTasks"]}}
        send({"id": message["id"], "result": initialized})
    elif method in ("session/new", "session/fork", "session/load"):
        servers = params.get("mcpServers", servers)
        session = params["sessionId"] if method == "session/load" else new_session()
        if method == "session/fork":
            log("forks.jsonl", {"from": params["sessionId"], "to": session})
        if method != "session/load":
            log("servers.jsonl", {"session": session, "servers": [s["name"] for s in servers]})
        opened = {} if method == "session/load" else {"sessionId": session}
        if method == "session/load":
            log("loads.jsonl", {"session": session})
        if HAS_MODES:
            modes.setdefault(session, MODES["currentModeId"])
            opened["modes"] = {**MODES, "currentModeId": modes[session]}
        send({"id": message["id"], "result": opened})
    elif method == "session/set_mode" and "keeps-mode" in sys.argv and running > 0:
        send({"id": message["id"], "error": {"code": -32600, "message": "not while a turn runs"}})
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
        # The user's words, inside Codync's tags (their message's, and a thread's note after it).
        text = check(params["prompt"][0]["text"])
        records, _ = came_home(text)
        joined.append(" ".join(map(heard, records)) or words_of(text)[-1])
        send({"id": message["id"], "result": {"outcome": "injected"}})
    elif method == "session/cancel":
        cancel.set()
    elif message.get("id") == "permission" and method is None:
        picked["option"] = message.get("result", {}).get("outcome", {}).get("optionId")
        permission.set()
    elif str(message.get("id", "")).startswith("plan-perm-") and method is None:
        plan_answers[message["id"]] = message.get("result", {}).get("outcome", {})
        plan_answered.set()
    elif "id" in message and method:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
