// A stand-in for the providers' APIs, for apps/desktop/e2e/cloud-import.spec.ts: point a local cloud's INSTABOX_API_URL,
// E2B_API_URL, BOAT_API_URL and BOXD_API_URL at it and no real machine is ever made. InstaBox lists `stub-awake`
// (running) and `stub-sleeper` (suspended; its start is refused like a free plan whose one awake machine is taken); E2B
// and boxd list none, and Boat refuses every key. Run with `node --experimental-strip-types test/e2e/provider-stub.ts [port]`; it prints its URL and logs each call.

import { createServer } from "node:http";
import { frames } from "../../machines/src/grpc-web.ts";

const machines = [
  { id: "m_stubawake", name: "stub-awake", state: "running" },
  { id: "m_stubsleeper", name: "stub-sleeper", state: "suspended" },
];

const server = createServer((req, res) => {
  const { pathname } = new URL(req.url ?? "/", "http://stub");
  const method = req.method ?? "GET";
  console.log(method, req.url);
  const json = (status: number, body: unknown) => res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
  const machine = machines.find((m) => pathname.startsWith(`/v1/machines/${m.id}`));
  if (pathname === "/v1/me") return json(200, { orgId: "org_stub" });
  if (pathname.endsWith("/invites")) return json(403, { error: { code: "missing_scope" } });
  if (pathname === "/v1/machines" && method === "GET") return json(200, { machines });
  if (machine && pathname.endsWith("/start")) {
    if (machine.state === "suspended") return json(402, { error: { code: "early_allowance_ended", message: "Pause another machine first", retryable: false } });
    return json(202, { id: "op_stub", machineId: machine.id, type: "start", state: "queued", error: null });
  }
  if (machine && pathname.endsWith("/exec")) return json(200, { stdout: "", stderr: "", exitCode: 0 });
  if (machine && method === "GET") return json(200, { id: machine.id, name: machine.name, state: machine.state, runtime: { ready: true } });
  if (pathname.startsWith("/v2/sandboxes")) return json(200, []);
  // boxd: every call works and answers an empty message (no machines in the list).
  if (pathname.startsWith("/boxd.api.v1.BoxdApi/")) {
    const trailer = new TextEncoder().encode("grpc-status: 0\r\n");
    const end = new Uint8Array(5 + trailer.length);
    end[0] = 0x80;
    new DataView(end.buffer).setUint32(1, trailer.length);
    end.set(trailer, 5);
    return res.writeHead(200, { "content-type": "application/grpc-web+proto" }).end(Buffer.concat([frames({}), end]));
  }
  // Boat takes no key here (cloud-key.spec.ts sends one Boat must refuse).
  if (pathname.startsWith("/sandboxes") || pathname === "/webhooks") return json(401, { ok: false, code: "unauthorized", message: "unauthorized" });
  return json(404, { error: { code: "not_found" } });
});

server.listen(Number(process.argv[2] ?? 0), "127.0.0.1", () => {
  const { port } = server.address() as { port: number };
  console.log(`provider stub: http://127.0.0.1:${port}`);
});
