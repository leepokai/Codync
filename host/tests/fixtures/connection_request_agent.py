"""ACP agent for the connector page's end-to-end checks (apps/desktop/e2e/connector-detail.spec.ts,
apps/maestro/connector-request.yaml): a prompt whose last line is `REQUEST <registryName>` asks for that connector with
the built-in connectors server's `request_connection`, so a connection request card shows in the chat; anything else
is answered with "ok". The last line is read from the user's words, without the tags around them."""

import json
import subprocess
import sys

from prompt_tags import check, unwrap

servers = []


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def say(text):
    update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
    send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})


def request(name):
    """Calls `request_connection` for `name` on the connectors server the host listed: its answer, as JSON text."""
    server = next(s for s in servers if s["name"] == "connectors")
    with subprocess.Popen(
        [server["command"], *server["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8"
    ) as p:

        def rpc(request_id, method, params):
            p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}) + "\n")
            p.stdin.flush()
            return json.loads(p.stdout.readline())

        rpc(0, "initialize", {"protocolVersion": "2025-06-18"})
        arguments = {"registryName": name, "reason": "to test the card"}
        out = rpc(1, "tools/call", {"name": "request_connection", "arguments": arguments})
        p.stdin.close()
        return json.dumps(out)


for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    if method == "initialize":
        capabilities = {"loadSession": False}
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": capabilities}})
    elif method == "session/new":
        servers = message["params"]["mcpServers"]
        send({"id": message["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        last = unwrap(check(message["params"]["prompt"][0]["text"])).splitlines()[-1]
        say("Requested: " + request(last.split(" ", 1)[1]) if last.startswith("REQUEST ") else "ok")
        send({"id": message["id"], "result": {"stopReason": "end_turn"}})
