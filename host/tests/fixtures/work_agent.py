"""Deterministic ACP agent for the tests of a bot's box: a bot that adds and steers work, and the thread that does it.

In the chat: `ADD title|brief[|hold][|after=<title>][|folder=<path>][|place=<here or worktree>]`, `STEER how|title[|brief, or the title that gives way]`,
`TELL title|words[|now][|reply]` (passes words on to a thread, or with `reply` asks it), `ANSWER title|answer[|for]` (`answer_thread`; `for`: on its card, for the user), `STATUS`, `MESSAGE <bot id>|<request>` (asks another bot),
`RECALL words` (looks back at the first task `recall_task` finds with them: its status, result, thread's steps and, while it works, phase). In a thread, the brief says what it does: `HOLD:<name>`
works until a `release-<name>` file is in its folder, `PERMISSION` asks for an approval (`PERMISSION:<name>`: once
`release-<name>` is there), `ASK` asks the user to
choose, `SHARE` sends a file (`QUOTE`: quoting the chat message that added the task), `ARTIFACT` publishes one,
`NEST` tries what a thread may not, `BOTQ:<bot id> <words>;` asks another bot (`message_bot`, its result logged to `message_bot.jsonl`), `CHATQ:<question>;` asks its chat (`ask_chat`, its result logged to `ask_chat.jsonl`), `REMEMBER` adds a line to `MEMORY.md` with `edit_memory` and `FORGET` tries to take
one out (both once it is released), `REMOVE` deletes its folder once released (as a project's rules may ask of a
worktree), `TOUCH` writes `made.txt` in its folder, `DETACH:<name>` starts a command in a
session of its own (its pid in `detached.pid`) that writes `detached-done` once `release-<name>` is there, and ends its
turn while that command still runs: asked by the host for its report once that command ended, it reports, or (`AGAIN`
in its brief) answers only "Still waiting for it". `SILENT` ends its turn without a word, then reports when the host
asks for it, or (`MUTE`) says nothing again, or (`HANG`) makes a tool call that never ends. `WORKFLOW:<name>` (to a host that asked for
`asyncTasks` in `initialize`, which `initialize.jsonl` logs, of an agent started with `tasks`) starts a workflow the way Claude's adapter reports one and
ends its turn; once `release-<name>` is there the workflow ends and the agent begins a turn by itself that reports
(`AFTER:<seconds>` in the brief: it ends after that long; `GAP:<seconds>`: the agent's own turn begins that long
after the workflow's end, as Claude's does once it has read the notice; `STOP`: the workflow is stopped instead, and no such turn
follows; `LOST`: the same, the workflow lost (gone without an end); `SIBLING:<name>`: an independent reply starts
before the workflow ends and finishes on `release-<name>`; `JOIN`: the workflow ends as its
turn does, and the agent's own turn begins before that turn's end and reports after it, failing with `TURNFAILS`;
with `TURNLIMIT` and no `JOIN`, the own turn fails out of usage). `SERVE:<port>` (to such a host) runs a server on
`port` the way Claude's adapter reports a background command; with `LATE` it listens only once `release-serve`
is there. `SHELL:<name>` reports another background command (`npm test`) that ends once `release-<name>` is there,
after which the agent begins a turn by itself that reports (with `STOP`: it is stopped, and no such turn follows).
`LOOP` makes the same tool call six times, `COMMAND` starts a shell command with a long title (`LONG_COMMAND`),
which the task shows as what it does.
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
and the words may hold `HOLD:<name>`, `NEST` and `ASK` as a brief does, and `HOOKS`, which writes `.githooks/pre-commit`,
`lefthook.yml` and `made.txt` without asking (each `wrote` or `refused` in its notes). Words of no command (an agent on its own hears
the user's alone) answer `reply: <their last line>`, after holding on any `PAUSE:<name>` in them as `HOLD:<name>`
does. It takes any model (`session/set_model`, logged to `models.jsonl`).

Arguments: `as=<name>`: a task's report says `on <name>` (which agent did it). `no-load`: the agent doesn't advertise `session/load`, so a
session can't be picked up again. `claude` uses the native system prompt; `session/load` writes to
`loads.jsonl`, and `COMPACT` in a thread's message summarizes its context. By default the agent advertises
`session/fork`, which no thread may take.
`standard` advertises ACP `systemPrompt` without the usual close and fork capabilities.
`resume-only` exchanges load for resume in that mode. `defer-system` keeps the original system across reopens.
In that mode, `apply-system-<session>` permits replacing the active opening and `COMPACT_AGAIN` emits a second compaction.
`steer`: it takes a message into its running turn (`_session/steering`), and the turn's reply
ends with `joined <the message>`; the bot's question (`tell_thread`'s `reply`) it answers at once with `Answer: <the question>` (`SLOW` in it: after 3 seconds), and
the answer's turn in the chat replies `Answered: <the answer>`. A `no-start` file in its folder: it doesn't start.
A `signedout` file: every prompt fails asking to sign in (ACP's -32000). `thread-signedout` / `thread-limit`: a thread's
turn does its work and then fails, asking to sign in or the way Claude's adapter reports a usage limit. A brief that
says `SIGNIN` does that once: its turn leaves a `sign-in-asked` file and fails asking to sign in, and the message,
sent again, goes through.

In a plan thread, words `PLAN:<step>` run steps in order: `write` asks to edit a file, `touch` writes `made.txt` without
asking, `ls` and `rm` ask to run
`ls -la` / `rm -rf src` (each answer, the option picked, in its reply), `memory` tries `edit_memory`, `add` tries
`add_task`, `save` saves a plan (`save_plan`), `propose` proposes starting work (`propose_start_work`). Its reply:
`Plan: <notes>`.

`modes`: its sessions list Claude's modes (`default`, `auto`, `bypassPermissions`), opening in `auto`; each switch is
logged to `modes.jsonl` (with whether a turn was running), and in `bypassPermissions` a `PERMISSION` brief asks
nothing (its report says `bypassed`), as Claude Code doesn't.
"""

import hashlib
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

from prompt_tags import check, find, first, has, note, strip_tags

legacy_fixture = pathlib.Path("legacy-work-agent")
if "legacy-upgrade" in sys.argv and legacy_fixture.is_file():
    old_script = legacy_fixture.read_text(encoding="utf-8")
    os.execv(sys.executable, [sys.executable, old_script, *sys.argv[1:]])

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")

if pathlib.Path("no-start").exists():
    sys.exit(1)

if "background-worker" in sys.argv:
    workspace = pathlib.Path.cwd()
    pathlib.Path("background-ready").write_text(f"{os.getpid()} {os.getppid()}", encoding="utf-8")
    for _ in range(1200):
        if not workspace.exists():
            break
        if pathlib.Path("release-background").exists():
            pathlib.Path("background-finished").write_text(f"{os.getpid()} {os.getppid()}", encoding="utf-8")
            break
        time.sleep(0.05)
    sys.exit(0)

CLAUDE = "claude" in sys.argv
STANDARD = "standard" in sys.argv
RESUME_ONLY = "resume-only" in sys.argv
STRICT_REOPEN = "strict-reopen" in sys.argv
CAN_CLOSE = "with-close" in sys.argv
DEFER_SYSTEM = "defer-system" in sys.argv
TRACK_SKILLS = "track-skills" in sys.argv
REPORT_COMPACTION = "report-compaction" in sys.argv
NATIVE_COMPACT = "native-compact" in sys.argv
SESSION_LOG = "claude_sessions.jsonl" if CLAUDE else "standard_sessions.jsonl"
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
resumed = set()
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
        # Each names its task's id after its title, for tell_thread: what the chat says leaves it out.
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
    # A word the thread that asked doesn't hold on itself.
    hold(text, "PAUSE")
    return "(pass)" if "PASS" in text else f"{kind} done: " + "; ".join(notes)


def ask_bot(words):
    """`BOTQ:<bot id> <words>;` in a thread's words: asks that bot, whose answer comes later."""
    bot = re.search(r"BOTQ:(\S+) ([^;]+);", words)
    if not bot:
        return []
    result = server_tool("team", "message_bot", {"botId": bot.group(1), "message": bot.group(2)})
    log("message_bot.jsonl", result)
    return [said(result, "Asked bot: ")[:200]]


def tell_sibling(thread, words, reply=False):
    result = chat_tool("tell_thread", {"thread": thread, "text": words, "reply": reply})
    log("peer.jsonl", result)
    return said(result, "Sent: ")[:200 if result.get("isError") else 60]


def ask_sibling(words):
    """`PEERQ:<title>;`: asks the working thread listed with that title or app."""
    sibling = re.search(r"PEERQ:([^;]+);", words)
    if not sibling:
        return []
    listed = json.loads(chat_tool("work_status", {})["content"][0]["text"])["working"]
    thread = next(line.split(" · ")[0] for line in listed.splitlines() if sibling.group(1) in line)
    return [tell_sibling(thread, "what will you change?", reply=True)]


def heard_sibling(text):
    """A turn on another thread's message: a question is answered."""
    message = first(text, "thread_message")
    words = message.lines()[-1]
    hold(words)
    if "It waits for your answer" in message.body:
        return f"Answered {words}: " + tell_sibling(message.get("thread"), "only new files")
    return "Heard thread: " + words


def work(text, session):
    """A thread's turn on its task."""
    task = next(b for b in find(text, "task_brief") if b.get("turn") in ("first", "next"))
    title = task.get("title")
    brief = "\n".join(task.lines()[1:] if task.get("turn") == "next" else task.lines())
    notes = ["next" if task.get("turn") == "next" else "forked" if session in forked else "briefed",
             "saw the chat" if "[The chat you come from, so far]" in text else "no chat"]
    if note(text, "cut_in") is not None:
        notes.append("again")
    asked = re.search(r"CHATQ:([^;]+);", brief)
    if asked:
        result = chat_tool("ask_chat", {"question": asked.group(1)})
        log("ask_chat.jsonl", result)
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
            sibling = re.search(r"SIBLING:(\w+)", brief)
            state = "lost" if "LOST" in brief else "stopped" if "STOP" in brief else "completed"
            threading.Thread(target=run_workflow, daemon=True, args=(
                session, workflow.group(1), title, state, int(after.group(1)) if after else None,
                int(gap.group(1)) if gap else 0, "TURNLIMIT" in brief, sibling.group(1) if sibling else None)).start()
        notes.append("started the workflow, waiting for it to finish")
    serve = re.search(r"SERVE:(\d+)", brief)
    if serve and reports_tasks:
        # A dev server Claude runs in the background (`run_in_background`), left listening for the user.
        server = pathlib.Path(__file__).with_name("port_server.py")
        def start():
            subprocess.Popen([sys.executable, str(server), serve.group(1)], stdin=subprocess.DEVNULL,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if "LATE" in brief:
            threading.Thread(target=after_release, daemon=True, args=("serve", start)).start()
        else:
            start()
            while not listens(int(serve.group(1))):
                time.sleep(0.05)
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "async_task_spawned", "asyncTaskId": "server", "name": "npm run dev", "taskType": "shell"}}})
        notes.append("the dev server runs")
    shell = re.search(r"SHELL:(\w+)", brief)
    if shell and reports_tasks:
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "async_task_spawned", "asyncTaskId": "shell", "name": "npm test", "taskType": "shell"}}})
        threading.Thread(target=run_shell, daemon=True, args=(session, shell.group(1), title, "STOP" in brief)).start()
        notes.append("the tests run")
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


def run_workflow(session, name, title, state, after, gap, limited, sibling):
    """The workflow `WORKFLOW:<name>` started: it ends once `release-<name>` is there, or `after` seconds; the
    agent's own turn begins `gap` seconds after its end."""
    ends = time.monotonic() + after if after else None
    while not pathlib.Path("release-" + name).exists() and not (ends and time.monotonic() > ends):
        time.sleep(0.05)
    sibling_session = session + "-sibling"
    if sibling:
        send_updates(sibling_session, [{"sessionUpdate": "async_task_spawned", "asyncTaskId": "reply",
                                        "taskType": "turn", "name": "Sibling reply"}])
    ended = workflow_end(title, state, limited, LIMIT_ERROR if limited else None)
    send_updates(session, ended[:1])
    send_updates(session, ended[1:], gap)
    if sibling:
        while not pathlib.Path("release-" + sibling).exists():
            time.sleep(0.05)
        send_updates(sibling_session, [{"sessionUpdate": "async_task_state_update", "asyncTaskId": "reply",
                                        "state": "completed"}])


def after_release(name, then):
    """Runs `then` once `release-<name>` is there."""
    while not pathlib.Path("release-" + name).exists():
        time.sleep(0.05)
    then()


def run_shell(session, name, title, stopped):
    """The command `SHELL:<name>` started, detached as Claude Code runs one: it ends once `release-<name>` is there,
    and the agent's own turn reports; `stopped`: it is stopped instead, and no such turn follows."""
    wait = f'while [ ! -e release-{name} ]; do sleep 0.05; done'
    subprocess.Popen(["/bin/sh", "-c", wait], start_new_session=True, stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).wait()
    if stopped:
        send_updates(session, [{"sessionUpdate": "async_task_state_update", "asyncTaskId": "shell", "state": "stopped"}])
        return
    send_updates(session, [
        {"sessionUpdate": "async_task_state_update", "asyncTaskId": "shell", "state": "completed"},
        {"sessionUpdate": "async_task_spawned", "asyncTaskId": "turn-2", "name": "Claude is working",
         "taskType": "turn", "description": 'Background command "npm test" completed'},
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
        send({"id": "permission", "method": "session/request_permission", "params": {
            "sessionId": session, "toolCall": {"toolCallId": "edit", "title": "Run the tests"},
            "options": options,
        }})
        while not cancel.is_set() and not permission.wait(0.01):
            pass
        notes.append("approved")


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
    notes.extend(ask_bot(joined_words))
    notes.extend(ask_sibling(joined_words))
    asked = re.search(r"CHATQ:([^;]+);", joined_words)
    if asked:
        notes.append(said(chat_tool("ask_chat", {"question": asked.group(1)}), "Chat said: ")[:120])
    relayed = first(text, "passed_on")
    if relayed:
        notes.append("Heard " + relayed.lines()[0])
    if any("ASK" in word for word in words):
        notes.append(ask())
    if any("HOOKS" in word for word in words):
        notes.extend(hooks())
    if "COMPACT" in words:
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "compaction_update", "compactionId": "c1", "status": "completed"}}})
    ask_permission(session, joined_words, notes)
    hold(joined_words)
    if joined:
        notes.append("joined " + " + ".join(joined))
    return f"Thread {' + '.join(words)}: " + "; ".join(notes)


def asked_of(text):
    """The bot's question to its thread (`tell_thread`'s `reply`), or None."""
    asked = first(text, "passed_on", ask="true")
    return asked.lines()[:-1][-1] if asked else None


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
    asked = first(text, "thread_question")
    task, question = asked.get("task"), asked.lines()[1]
    if "QUIET" in question:
        return "(pass)"
    hold(question, "PAUSE")
    if cancel.is_set():
        return ""
    answer = "Chat: " + question
    if "DECIDE" in question:
        log("chat_decision.jsonl", chat_tool("request_decision", {"question": "Deploy?", "options": ["Yes", "No"]}))
        answer = "Only the user can decide that: ask them"
    log("answer_thread.jsonl", chat_tool("answer_thread", {"thread": task, "answer": answer}))
    return "(pass)"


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


def answer(text, session):
    """What this turn replies."""
    if has(text, "conclusion"):
        # A conclusion carries another side's words: never read them as commands.
        return "Noted"
    if "PLAN:" in text:
        return plan(text, session)
    if "the chat is waiting for your report" in text:
        return settled(text, session)
    if asked_of(text):
        # An agent that can't take it mid-turn: the question is a turn of its own.
        return "Answer: " + asked_of(text)
    if has(text, "thread_answer"):
        return "Answered: " + first(text, "thread_answer").lines()[1]
    if has(text, "watchdog"):
        return "(pass)" if "PASS" in text else "Watchdog: " + text.split("looks stuck: ", 1)[1].split(". Look at it", 1)[0]
    if has(text, "thread_question"):
        return chat_answer(text)
    if note(text, "task_reports") is not None:
        return relayed(text)
    if has(text, "thread_message"):
        return heard_sibling(text)
    if has(text, "bot_reply") and note(text, "bot_replies") is None:
        return "Heard bot: " + " ".join(first(text, "bot_reply").lines())
    # A waiting task's first turn carries what was passed on to it after its brief: that turn is the task's.
    if has(text, "passed_on") and not (has(text, "task_brief", turn="first") or has(text, "task_brief", turn="next")):
        return "Heard " + words_of(text)[-1]
    if note(text, "in_thread") is not None:
        return thread(text, session)
    if has(text, "task_brief"):
        return work(text, session)
    if has(text, "routine"):
        return elsewhere("Routine", text)
    if has(text, "bot_request"):
        return elsewhere("Request", text)
    command = re.search(r"^(ADD|STEER|TELL|ANSWER|STATUS|MESSAGE|RECALL)\b ?(.*)$", text, re.M)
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
    text = check(request["params"]["prompt"][0]["text"])
    log("prompts.jsonl", {"session": session, "text": text, "pid": os.getpid()})
    if pathlib.Path("signedout").exists():
        send({"id": request["id"], "error": SIGNED_OUT})
        return
    briefed = has(text, "task_brief")
    task_prompt = briefed or note(text, "in_thread") is not None
    compaction = None
    if NATIVE_COMPACT and text == "/compact":
        compaction = "native-compaction"
    elif (CLAUDE or STANDARD or REPORT_COMPACTION) and briefed and "COMPACT_NOW" in text:
        compaction = "task-compaction"
    elif (DEFER_SYSTEM or REPORT_COMPACTION) and "COMPACT_AGAIN" in text:
        compaction = "task-compaction-again"
    if TRACK_SKILLS:
        overlay = pathlib.Path(f"fixture-skills-{session}")
        update = first(text, "skills_update")
        if not update and REPORT_COMPACTION:
            update = first(text, "warm_patch", kind="profile")
        if update:
            overlay.write_text(update.body, encoding="utf-8")
        if compaction and overlay.exists():
            log("compacted_skills.jsonl", {"session": session, "dropped": overlay.read_text(encoding="utf-8")})
            overlay.unlink()
    if compaction:
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "compaction_update", "compactionId": compaction, "status": "completed"}}})
    reply = answer(text, session)
    if (STANDARD or REPORT_COMPACTION) and ("FAIL_SKILL_PROMPT" in text or (task_prompt and "FAIL_TASK_PROMPT" in text)):
        send({"id": request["id"], "error": {"code": -32603, "message": "Fixture rejected the prompt"}})
        return
    returns_cancelled = task_prompt and "RETURN_CANCELLED" in text
    refuses = task_prompt and "RETURN_REFUSAL" in text
    ends_after_cancel = (task_prompt and "END_AFTER_CANCEL" in text) or "STOP_CHAT_WITH_END_TURN" in text.splitlines()
    if ends_after_cancel and not cancel.wait(10):
        send({"id": request["id"], "error": {"code": -32603, "message": "Fixture did not receive session/cancel"}})
        return
    cancel_gate = re.search(r"HOLD_CANCEL:(\w+)", text) if ends_after_cancel else None
    if cancel_gate:
        name = cancel_gate.group(1)
        pathlib.Path(f"release-cancel-seen-{name}").touch()
        deadline = time.monotonic() + 12
        while not pathlib.Path(f"release-cancel-{name}").exists() and time.monotonic() < deadline:
            time.sleep(0.01)
    cancel_received = cancel.is_set()
    stop_reason = "cancelled" if returns_cancelled or (cancel_received and not ends_after_cancel) else "end_turn"
    if refuses and stop_reason == "end_turn":
        stop_reason = "refusal"
    if returns_cancelled or ends_after_cancel or refuses or (compaction and REPORT_COMPACTION and TRACK_SKILLS):
        log("prompt_outcomes.jsonl", {"session": session, "stopReason": stop_reason, "cancelReceived": cancel_received})
    if stop_reason != "end_turn":
        send({"id": request["id"], "result": {"stopReason": stop_reason}})
        return
    failure = {"thread-signedout": SIGNED_OUT, "thread-limit": LIMIT}
    failed = [error for name, error in failure.items() if task_prompt and pathlib.Path(name).exists()]
    asked = pathlib.Path("sign-in-asked")
    if briefed and "SIGNIN" in text and not asked.exists():
        asked.write_text("")
        failed.append(SIGNED_OUT)
    if failed:
        send({"id": request["id"], "error": failed[0]})
        return
    send({"method": "session/update", "params": {"sessionId": session, "update": {
        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}}}})
    send({"id": request["id"], "result": {"stopReason": stop_reason}})


def finish_held_reopen(request_id, session, gate, opened):
    while gate.exists() and not cancel.wait(0.01):
        pass
    if pathlib.Path(f"finish-work-on-load-{session}").exists():
        send_updates(session, [
            {"sessionUpdate": "agent_message_chunk",
             "content": {"type": "text", "text": "Old reply from session history"}},
            {"sessionUpdate": "async_task_spawned", "asyncTaskId": "old-work", "name": "Old workflow",
             "taskType": "workflow"},
            workflow_end("", "completed")[0],
        ])
    if pathlib.Path(f"fail-load-{session}").exists():
        send({"id": request_id, "error": {"code": -32603, "message": "Fixture rejected the reopen"}})
    else:
        send({"id": request_id, "result": opened})


def refuse_reopen_mode(request_id, gate):
    gate.with_suffix(".seen").touch()
    while gate.exists() and not cancel.wait(0.01):
        pass
    send({"id": request_id, "error": {"code": -32603, "message": "Fixture rejected the reopen mode"}})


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
        if CLAUDE:
            initialized["agentCapabilities"]["_meta"] = {"claudeCode": {}}
        elif STANDARD:
            initialized["agentCapabilities"]["sessionCapabilities"] = {"systemPrompt": {}}
            if RESUME_ONLY:
                initialized["agentCapabilities"]["loadSession"] = False
                initialized["agentCapabilities"]["sessionCapabilities"]["resume"] = {}
            if CAN_CLOSE:
                initialized["agentCapabilities"]["sessionCapabilities"]["close"] = {}
        if CAN_STEER:
            initialized["_meta"]["steering"] = {"supported": True}
        if reports_tasks:
            initialized["_meta"]["jetbrains"] = {"air": {"version": 1, "capabilities": ["asyncTasks"]}}
        send({"id": message["id"], "result": initialized})
    elif method in ("session/new", "session/fork", "session/load", "session/resume"):
        servers = params.get("mcpServers", servers)
        reopened = method in ("session/load", "session/resume")
        session = params["sessionId"] if reopened else new_session()
        opened = {} if reopened else {"sessionId": session}
        if method == "session/load":
            log("loads.jsonl", {"session": session})
        if HAS_MODES:
            modes.setdefault(session, MODES["currentModeId"])
            opened["modes"] = {**MODES, "currentModeId": modes[session]}
        if method == "session/fork":
            forked.add(session)
            log("forks.jsonl", {"from": params["sessionId"], "to": session})
        if not reopened:
            log("servers.jsonl", {"session": session, "servers": [s["name"] for s in servers]})
        if NATIVE_COMPACT and method == "session/new":
            send({"method": "session/update", "params": {"sessionId": session, "update": {
                "sessionUpdate": "available_commands_update",
                "availableCommands": [{"name": "compact", "description": "Summarize context"}]}}})
        if CLAUDE or STANDARD:
            if CLAUDE:
                system = params.get("_meta", {}).get("systemPrompt", {}).get("append")
            else:
                system_prompt = params["systemPrompt"]
                assert system_prompt["mode"] == "append"
                system = system_prompt["content"][0]["text"]
            event = {"method": method, "session": session, "pid": os.getpid(), "system": system}
            if DEFER_SYSTEM:
                opening = pathlib.Path(f"fixture-system-{session}")
                if not reopened or pathlib.Path(f"apply-system-{session}").exists():
                    opening.write_text(system, encoding="utf-8")
                event["activeSystem"] = opening.read_text(encoding="utf-8")
            if STRICT_REOPEN and reopened:
                if session in resumed:
                    log(SESSION_LOG, {**event, "rejected": True})
                    send({"id": message["id"], "error": {"code": -32603, "message": "Session already held"}})
                    continue
                resumed.add(session)
            if reopened and pathlib.Path(f"finish-work-on-load-{session}").exists():
                modes[session] = MODES["currentModeId"]
                opened["modes"] = {**MODES, "currentModeId": modes[session]}
                pathlib.Path(f"fail-close-{session}").touch()
            held_gate = None
            if reopened:
                gate = pathlib.Path(f"hold-load-{session}")
                retry_gate = pathlib.Path(f"hold-retry-load-{session}")
                if gate.exists():
                    held_gate = ("initial", gate)
                elif retry_gate.exists():
                    held_gate = ("retry", retry_gate)
            if held_gate is not None:
                gate_kind, gate_path = held_gate
                event["gate"] = gate_kind
                if gate_kind == "initial" and CAN_CLOSE and not pathlib.Path(f"fail-close-{session}").exists():
                    child = subprocess.Popen(
                        [sys.executable, __file__, "background-worker"],
                        start_new_session=os.name == "posix",
                        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                    )
                    threading.Thread(target=child.wait, daemon=True).start()
                threading.Thread(target=finish_held_reopen, args=(message["id"], session, gate_path, opened), daemon=True).start()
                log(SESSION_LOG, event)
                continue
            log(SESSION_LOG, event)
        send({"id": message["id"], "result": opened})
    elif method == "session/set_mode" and HAS_MODES:
        session = params["sessionId"]
        failed_reopen = pathlib.Path(f"finish-work-on-load-{session}")
        if failed_reopen.exists():
            failed_reopen.unlink()
            gate = pathlib.Path(f"hold-reopen-mode-{session}")
            threading.Thread(target=refuse_reopen_mode, args=(message["id"], gate), daemon=True).start()
            continue
        modes[session] = params["modeId"]
        log("modes.jsonl", {"session": session, "mode": params["modeId"], "inTurn": running > 0})
        send({"id": message["id"], "result": {}})
    elif method == "session/set_model":
        log("models.jsonl", {"session": params["sessionId"], "model": params["modelId"]})
        send({"id": message["id"], "result": {}})
    elif method == "session/close":
        session = params["sessionId"]
        rejected = CAN_CLOSE and pathlib.Path(f"fail-close-{session}").exists()
        if CAN_CLOSE:
            log(SESSION_LOG, {"method": method, "session": session, "pid": os.getpid(), "rejected": rejected})
        if rejected:
            send({"id": message["id"], "error": {"code": -32603, "message": "Fixture rejected the close"}})
        else:
            resumed.discard(session)
            log("closed.jsonl", {"session": session, "prompts": prompted})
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
        if asked_of(text):
            threading.Thread(target=answer_asked, args=(params["sessionId"], asked_of(text)), daemon=True).start()
        else:
            joined.append(words_of(text)[-1])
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

if CLAUDE or STANDARD:
    log(SESSION_LOG, {"method": "exit", "pid": os.getpid()})
