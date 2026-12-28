"""An agent that reaches a helper of its own on loopback, as Antigravity's server reaches its harness over
ws://localhost:<port>/: it picks the proxy the way `websockets` does (urllib's bypass list, then its proxies: ws,
socks, https, http) and, as `websockets` without `python-socks` does, fails a SOCKS proxy with an ImportError, which
the server answers as an internal error. Standard library only."""

import json
import socket
import sys
import urllib.request


def proxy_for(host, port):
    if urllib.request.proxy_bypass(f"{host}:{port}"):
        return None
    proxies = urllib.request.getproxies()
    for scheme in ("ws", "socks", "https", "http"):
        if proxies.get(scheme):
            return proxies[scheme]
    return None


def reach_helper():
    server = socket.create_server(("127.0.0.1", 0))
    port = server.getsockname()[1]
    proxy = proxy_for("localhost", port)
    if proxy is not None and (proxy.startswith("socks") or "socks" in urllib.request.getproxies()):
        raise ImportError("connecting through a SOCKS proxy requires python-socks")
    if proxy is not None:
        raise OSError(f"sent ws://localhost:{port}/ to the proxy {proxy}")
    socket.create_connection(("127.0.0.1", port)).close()
    server.close()


for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    if msg["method"] == "session/new":
        try:
            reach_helper()
            reply = {"result": {"sessionId": "s1"}}
        except (ImportError, OSError) as e:
            reply = {"error": {"code": -32603, "message": "Internal error", "data": str(e)}}
    else:
        reply = {"result": {"protocolVersion": 1}}
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], **reply}), flush=True)
