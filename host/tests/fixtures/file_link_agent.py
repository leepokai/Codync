"""ACP fixture for a report linked by its path (#779): writes `report.md` in its working folder and answers with an
ordinary Markdown link to it by absolute path, `[Open report](/abs/path/report.md)`, the way a bot hands over a file,
after a web link that still opens (a page that is only text: the website's animated home page kept a CI phone busy)
and a bare URL with trailing punctuation, which linkifies without the comma."""
import json
import os
import sys


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(value):
    send({"method": "session/update", "params": {"sessionId": "file-link", "update": value}})


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if method == "initialize":
        result = {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}
    elif method == "session/new":
        result = {"sessionId": "file-link"}
    elif method == "session/prompt":
        path = os.path.abspath("report.md")
        with open(path, "w", encoding="utf-8") as report:
            report.write("# Report\n\nAll good.\n")
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"Done, see [the docs](https://codync.dev/robots.txt).\n\nBare https://codync.dev/bare, as written.\n\n[Open report]({path})"}})
        result = {"stopReason": "end_turn"}
    else:
        continue
    send({"id": request["id"], "result": result})
