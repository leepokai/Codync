"""A scripted ACP agent that answers every turn with twelve short paragraphs ("Fold line <n>: ..."): a reply long
enough for a conversation between bots to fold it (the message fold, apps/desktop/e2e/message-fold.spec.ts and
apps/maestro/message-fold.yaml)."""

import json
import sys

TEXT = "\n\n".join(f"Fold line {i}: the quick brown fox jumps over the lazy dog." for i in range(1, 13))


def send(message):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
    sys.stdout.flush()


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if method == "initialize":
        send({"id": request["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": request["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": TEXT}}
        send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})
        send({"id": request["id"], "result": {"stopReason": "end_turn"}})
