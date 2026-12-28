"""Self-check for release-deploy.py's pure parts: python3 tools/release-deploy-test.py

The whole script, against fake wrangler, npm and gh and a fake production, runs in tools/release-pr-test.mjs."""

import importlib.util
import pathlib
import sys

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("deploy", pathlib.Path(__file__).with_name("release-deploy.py"))
deploy = importlib.util.module_from_spec(spec)
sys.modules["deploy"] = deploy  # dataclasses look their module up
spec.loader.exec_module(deploy)

index = pathlib.Path(__file__).parent.parent.joinpath("cloud/src/index.ts").read_text()
table = deploy.routes(index)
assert len(table) > 40 and ("GET", r"^\/v1\/health$") in table, table[:3]
# Every route in the real table gets a path its own pattern matches: none goes unprobed.
assert all(deploy.probe_path(s) for _, s in table), [s for _, s in table if not deploy.probe_path(s)]
assert deploy.probe_path("^/v1/computers/${ID}/grants/${ID}$") == "/v1/computers/probe/grants/probe"
assert deploy.probe_path(r"^\/\.well-known\/oauth-protected-resource(?:\/mcp)?$") == "/.well-known/oauth-protected-resource"
assert deploy.probe_path(r"^\/(?:mcp|\.well-known\/oauth-[a-z-]+(?:\/mcp)?)$") == "/mcp"
assert deploy.probe_path(r"^\/v1\/relay\/device\/([^/]+)$") == "/v1/relay/device/probe"
assert deploy.probe_path(r"^\/v1\/(\d{3})\/x$") is None  # a pattern it can't fill: the deploy refuses

P = deploy.Probe
judge = lambda p, status, body=b"": deploy.judge(p, status, {}, body)  # noqa: E731
no_route = b'{"error":{"code":"notFound","message":"no such route"}}'
assert judge(P("GET", "/n", new=True), 401) is None
assert "missing" in judge(P("GET", "/n", new=True), 404, no_route)
# A new route whose handler answers 404 for the placeholder id is there: only the router's own 404 means missing.
assert judge(P("POST", "/v1/hooks/probe/probe", new=True), 404, b'{"error":{"code":"notFound","message":"notFound"}}') is None
assert judge(P("GET", "/n", new=True), 502) == "502"
assert judge(P("GET", "/o", before=401), 401) is None
assert judge(P("GET", "/o", before=404), 404) is None  # a handler's own 404 for an unknown id stays as it was
assert judge(P("GET", "/o", before=401), 404) == "404, was 401"
assert judge(P("GET", "/o", before=401), 500) == "500, was 401"
assert judge(P("GET", "/o", before=503), 503) is None
assert judge(P("GET", "/o", before=401), 0) == "no answer"

health = P("GET", "/health", check=deploy.health)
assert deploy.judge(health, 200, {}, b'{"ok": true}') is None
assert deploy.judge(health, 200, {}, b'{"ok":false}')
discord = P("GET", "/", check=deploy.discord_authorize)
assert deploy.judge(discord, 302, {"Location": "https://discord.com/oauth2/authorize?x=1"}, b"") is None
assert deploy.judge(discord, 302, {"Location": "https://evil.example/"}, b"")

assert deploy.json_out('⛅️ wrangler 4\n[{"results":[{"name":"0001_init.sql"}]}]') == [{"results": [{"name": "0001_init.sql"}]}]
assert deploy.LIVE_SHA.search(deploy.MESSAGE.format(sha="a" * 40))[1] == "a" * 40
# Every status maps to its exit code, and an unexpected error to what production went through.
assert {deploy.STATUS_EXIT[s] for s in deploy.UNEXPECTED.values()} == {1, 2, 4}
assert deploy.STATUS_EXIT["rolled_back"] == 3 and deploy.STATUS_EXIT["planned"] == 0
# The router's message the new-route check reads is the one cloud/src/index.ts answers with.
assert 'new ApiError("notFound", "' + deploy.NO_ROUTE.decode() + '")' in index
print("ok")
