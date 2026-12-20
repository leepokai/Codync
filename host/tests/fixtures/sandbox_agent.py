"""Deterministic ACP agent for the Bot Sandbox tests. Each prompt runs the `DO:<step>` words in it, in order, without
asking (as an agent in a mode that never asks), and answers `<step>=<what came of it>` for each, joined with `; `:

`write:<path>` creates or changes a file (`wrote` | `refused`), `read:<path>` reads one (`read` | `refused`),
`link:<target>|<path>` makes a symlink at `path` and writes through it, `serve:<command>` asks for a dev server,
`connect:<ip>:<port>` opens a connection of its own (`open` | `refused`), `udp:<ip>:<port>` sends a packet, `proxy:<host>` asks
the proxy its environment names for `host` (`blocked`, or `let` through to wherever it leads),
`tool:<server>.<tool>:<json>` calls one of Codync's tools, `servers` lists the MCP servers it got, `token` says whether
they carry a token of their own. `~` in a path is the home. Arguments: `modes`: sessions list Codex's presets.
"""

import json
import os
import pathlib
import re
import socket
import subprocess
import sys
import urllib.parse

servers = []
sessions = 0
PRESETS = ["read-only", "workspace", "agent", "agent-full-access"]


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def path_of(text):
    return pathlib.Path(os.path.expanduser(text))


def write(text):
    path = path_of(text)
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with open(path, "a", encoding="utf-8") as f:
            f.write("changed\n")
        return "wrote"
    except OSError:
        return "refused"


def read(text):
    try:
        path_of(text).read_bytes()
        return "read"
    except OSError:
        return "refused"


def link(text):
    target, at = text.split("|")
    try:
        path_of(at).unlink(missing_ok=True)
        path_of(at).symlink_to(path_of(target))
    except OSError:
        return "refused"
    return write(at)


def connect(text, kind=socket.SOCK_STREAM):
    ip, port = text.rsplit(":", 1)
    with socket.socket(socket.AF_INET, kind) as s:
        s.settimeout(5)
        try:
            s.connect((ip, int(port)))
            s.send(b"hello")
            return "open"
        except OSError:
            return "refused"


def proxy(host):
    at = urllib.parse.urlsplit(os.environ["HTTPS_PROXY"])
    with socket.create_connection((at.hostname, at.port)) as s:
        s.sendall(f"CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n".encode())
        status = s.recv(64).split()[1]
    return "blocked" if status == b"403" else "let"


def tool(text):
    name, arguments = text.split(":", 1)
    server_name, tool_name = name.split(".")
    server = next((s for s in servers if s["name"] == server_name), None)
    if server is None:
        return f"no {server_name} server"
    env = {**os.environ, **{e["name"]: e["value"] for e in server.get("env") or []}}
    with subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          encoding="utf-8", env=env) as mcp:
        def rpc(identifier, method, params):
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": identifier, "method": method, "params": params}) + "\n")
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())

        rpc(1, "initialize", {"protocolVersion": "2025-06-18"})
        result = rpc(3, "tools/call", {"name": tool_name, "arguments": json.loads(arguments)})["result"]
        mcp.stdin.close()
    return ("error " if result.get("isError") else "ok ") + result["content"][0]["text"]


def do(step):
    kind, _, rest = step.partition(":")
    if kind == "servers":
        return ",".join(sorted(s["name"] for s in servers))
    if kind == "token":
        names = {e["name"] for s in servers for e in s.get("env") or []}
        return "own" if "CODYNC_TOKEN" in names else "computer"
    return {"write": write, "read": read, "link": link, "tool": tool, "connect": connect, "proxy": proxy,
            "udp": lambda at: connect(at, socket.SOCK_DGRAM)}[kind](rest)


for line in sys.stdin:
    message = json.loads(line)
    method, identifier, params = message.get("method"), message.get("id"), message.get("params") or {}
    if identifier is None or method is None:
        continue
    if method == "initialize":
        result = {"protocolVersion": 1, "agentInfo": {"name": "sandbox-fixture", "version": "1"},
                  "agentCapabilities": {"loadSession": True}}
    elif method in ("session/new", "session/load"):
        sessions += 1
        servers = params["mcpServers"]
        result = {"sessionId": params.get("sessionId") or f"s{os.getpid()}-{sessions}"}
        if "modes" in sys.argv:
            result["modes"] = {"currentModeId": "agent", "availableModes": [
                {"id": p, "name": "Auto review" if p == "agent" else p} for p in PRESETS]}
    elif method == "session/prompt":
        text = "\n".join(p["text"] for p in params["prompt"] if p["type"] == "text")
        notes = [f"{step.split(':')[0]}={do(step)}" for step in re.findall(r"DO:(.+?)(?= DO:|;;|\n|$)", text)]
        send({"method": "session/update", "params": {"sessionId": params["sessionId"], "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": f"pid {os.getpid()} did: " + "; ".join(notes)}}}})
        result = {"stopReason": "end_turn"}
    else:
        result = {}
    send({"id": identifier, "result": result})
