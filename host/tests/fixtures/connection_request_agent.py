"""ACP agent for the connector page's end-to-end checks (apps/desktop/e2e/connector-detail.spec.ts,
apps/maestro/connector-request.yaml): a prompt whose last line is `REQUEST <registryName>` asks for that connector with
the built-in connectors server's `request_connection`, so a connection request card shows in the chat, and `CONNECT
<connectorId>` for an installed one (apps/desktop/e2e/connector-sign-in.spec.ts); `LOGIN <site>`
asks for a login with `request_login`, and `SECRET <connectorId>` for an installed connector's key with `request_secret`
(both apps/desktop/e2e/waiting-cards.spec.ts); `APP <toolkit>` asks for an app such as gmail with `request_app`
(apps/desktop/e2e/app-request.spec.ts); anything else is answered with "ok".
The last line is read from the user's words, without the tags around them, nor the note that follows them in a thread."""

import json
import subprocess
import sys

from prompt_tags import check, find, unwrap

servers = []


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def say(text):
    update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
    send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})


def request(tool, arguments):
    """Calls connectors tool `tool` with `arguments` on the connectors server the host listed: its answer, as JSON text."""
    server = next(s for s in servers if s["name"] == "connectors")
    with subprocess.Popen(
        [server["command"], *server["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8"
    ) as p:

        def rpc(request_id, method, params):
            p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}) + "\n")
            p.stdin.flush()
            return json.loads(p.stdout.readline())

        rpc(0, "initialize", {"protocolVersion": "2025-06-18"})
        out = rpc(1, "tools/call", {"name": tool, "arguments": arguments})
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
        text = check(message["params"]["prompt"][0]["text"])
        said = find(text, "user_message")
        last = said[-1].lines()[-1] if said else unwrap(text).splitlines()[-1]
        command, _, name = last.partition(" ")
        if command == "REQUEST":
            say("Requested: " + request("request_connection", {"registryName": name, "reason": "to test the card"}))
        elif command == "CONNECT":
            say("Requested: " + request("request_connection", {"connectorId": name, "reason": "to test the card"}))
        elif command == "LOGIN":
            say("Requested: " + request("request_login", {"site": name, "reason": "to test the card"}))
        elif command == "APP":
            say("Requested: " + request("request_app", {"toolkit": name, "reason": "to test the card"}))
        elif command == "SECRET":
            key = {"connectorId": name, "field": "API_KEY", "location": "env", "reason": "to test the card"}
            say("Requested: " + request("request_secret", key))
        else:
            say("ok")
        send({"id": message["id"], "result": {"stopReason": "end_turn"}})
