#!/usr/bin/env python3
"""Claude Code on `stream-json`, as Codync's adapter drives it, replaying what a real one wrote.

`FAKE_CLAUDE_LINES` names a capture (real ones in `host/crates/agent/src/native/fixtures/`, cut or made by hand in
`host/tests/fixtures/`): each user message gets its lines, with the capture's message uuid swapped for the one sent,
so the adapter reads its echo; `FAKE_CLAUDE_FIRST=<n>`: only its first `n` lines, and `FAKE_CLAUDE_EXIT`: it exits
after them, as a Claude Code that died; `FAKE_CLAUDE_HOOK_DROP`: user messages get no lines (the `UserPromptSubmit`
hooks still run), and an `interrupt` with `cancel_queued` drops them unechoed and writes the capture's first `result`;
`FAKE_CLAUDE_QUEUED_DROP`: user messages get no lines (still queued), and an `interrupt` with `cancel_queued` answers
that it cancelled them, with no `result`; `FAKE_CLAUDE_INTERRUPTED`: an `interrupt` writes the capture's first `result`,
as the end of the turn it stopped. `FAKE_CLAUDE_MODELS`: `initialize` answers with that JSON model list, and
`set_model` takes a model the list names by value or `resolvedModel`, or an alias of `FAKE_CLAUDE_ALIASES` (JSON, alias
to model id), answering with the model it runs, and refuses any other as Claude Code does; `FAKE_CLAUDE_QUITS_ON`: it
exits at `set_model` of that model, unanswered. `FAKE_CLAUDE_LAUNCHES`: each start adds its arguments to that file in the
folder it starts in, a JSON line each, with the text of each file it was given in place of the file's path. `claude auth
status` says signed out. Every other control request is answered with an empty success.
"""

import json
import os
import sys
import time

CAPTURED_UUID = "11111111-1111-4111-8111-111111111111"

if "auth" in sys.argv[1:]:
    print(json.dumps({"loggedIn": False}))
    sys.exit(0)

FILE_FLAGS = ("--system-prompt-file", "--append-system-prompt-file", "--settings", "--mcp-config")


def read_files(args):
    """`args` with the file each of `FILE_FLAGS` names replaced by its text; Claude Code reads them as it starts."""
    said = []
    for flag, arg in zip([None, *args], args):
        if flag in FILE_FLAGS:
            with open(arg, encoding="utf-8", newline="") as file:
                arg = file.read()
        said.append(arg)
    return said


ARGS = read_files(sys.argv[1:])
if "CODYNC_LAUNCH_DIR" in os.environ:
    # The adapter's own: a Codync started from here would put its bots' files there.
    sys.exit("CODYNC_LAUNCH_DIR reached Claude Code")

if "FAKE_CLAUDE_LAUNCHES" in os.environ:
    with open(os.environ["FAKE_CLAUDE_LAUNCHES"], "a", encoding="utf-8") as launches:
        launches.write(json.dumps(ARGS) + "\n")

with open(os.environ["FAKE_CLAUDE_LINES"], encoding="utf-8") as f:
    LINES = f.read().splitlines()[:int(os.environ.get("FAKE_CLAUDE_FIRST", "0")) or None]


def write(line):
    sys.stdout.write(line + "\n")
    sys.stdout.flush()


MODELS = json.loads(os.environ.get("FAKE_CLAUDE_MODELS", "null"))
ALIASES = json.loads(os.environ.get("FAKE_CLAUDE_ALIASES", "{}"))


def model_answer(request):
    """`initialize`'s or `set_model`'s answer from `FAKE_CLAUDE_MODELS`; `None`: the model is refused."""
    if request.get("subtype") == "initialize":
        return {"models": MODELS}
    model = request.get("model")
    listed = next((m for m in MODELS if model in (m.get("value"), m.get("resolvedModel"))), None)
    if listed:
        return {"model": listed.get("resolvedModel", model)}
    return {"model": ALIASES[model]} if model in ALIASES else None


queued = []
for raw in sys.stdin:
    message = json.loads(raw)
    if message.get("type") == "control_request":
        request = message.get("request", {})
        answer = {}
        if "FAKE_CLAUDE_QUEUED_DROP" in os.environ and request.get("subtype") == "interrupt" and request.get("cancel_queued"):
            answer = {"still_queued": [], "cancelled": queued}
            queued = []
        response = {"subtype": "success", "request_id": message["request_id"], "response": answer}
        if request.get("subtype") == "set_model" and request.get("model") == os.environ.get("FAKE_CLAUDE_QUITS_ON"):
            sys.exit(1)
        if MODELS is not None and request.get("subtype") in ("initialize", "set_model"):
            answer = model_answer(request)
            response["response"] = answer
            if answer is None:
                response = {"subtype": "error", "request_id": message["request_id"],
                            "error": f"Model '{request.get('model')}' not found", "error_code": "not_found"}
        write(json.dumps({"type": "control_response", "response": response}))
        stops = "FAKE_CLAUDE_HOOK_DROP" in os.environ and request.get("cancel_queued")
        if request.get("subtype") == "interrupt" and (stops or "FAKE_CLAUDE_INTERRUPTED" in os.environ):
            write(next(line for line in LINES if json.loads(line).get("type") == "result"))
    elif message.get("type") == "user" and "FAKE_CLAUDE_QUEUED_DROP" in os.environ:
        queued.append(message["uuid"])
    elif message.get("type") == "user" and "FAKE_CLAUDE_HOOK_DROP" not in os.environ:
        for line in LINES:
            write(line.replace(CAPTURED_UUID, message["uuid"]))
            time.sleep(0.01)
        if "FAKE_CLAUDE_EXIT" in os.environ:
            sys.exit(1)
