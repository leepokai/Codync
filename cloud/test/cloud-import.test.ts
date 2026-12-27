// Adding a machine already in the user's provider account, E2B as a provider, and cloud computers joining the owner's
// codync-network through sealed invites (all stubbed).

import { describe, expect, it } from "vitest";
import { connectMessages } from "../machines/src";
import { saveCredential } from "../src/cloud-credentials";
import { keepAwake, wake } from "../src/cloud-machines";
import { call, env, newHost } from "./helpers";
import { boat, calls, cc, forbidden, hostClaim, instaboxApi, instaboxTicket, spyFetch, uid, withInstaboxKey, withKey } from "./cloud-helpers";

const IBX = "https://api.instabox.sh";
const E2B = "https://api.e2b.app";
const E2B_KEY = `e2b_${"0a".repeat(20)}`;

describe("adding a machine from the provider account", () => {
  it("lists the machines Codync doesn't know, adds one with Codync's setup, and leaves it there when deleted", async () => {
    const userId = uid();
    await withInstaboxKey(userId);
    const list = { "GET /v1/machines?limit=200": [200, { machines: [{ id: "m_test", name: "codync-cloud-test", state: "suspended" }, { id: "m_other", name: "other", state: "running" }] }] } as const;
    instaboxApi("running", list as never);
    const listed = await cc("GET", userId, "/v1/cloud-computers/importable?provider=instabox");
    expect(listed.body).toEqual({ machines: [{ providerId: "m_test", name: "codync-cloud-test", state: "stopped" }, { providerId: "m_other", name: "other", state: "running" }] });

    const fetch = instaboxApi("running", list as never);
    const added = await cc("POST", userId, "/v1/cloud-computers", { provider: "instabox", providerId: "m_test", name: "codync-cloud-test" });
    expect(added.body.cloudComputer).toMatchObject({ name: "codync-cloud-test", provider: "instabox", imported: true, state: "running" });
    // No machine made: read, then set up at once with a claim ticket of its own.
    expect(calls(fetch)).toEqual([`GET ${IBX}/v1/machines/m_test`, `GET ${IBX}/v1/machines/m_test`, `POST ${IBX}/v1/machines/m_test/exec`]);
    expect(instaboxTicket(fetch)).toMatchObject({ userId, approval: "auto" });

    // It's no longer offered, and can't be added twice.
    instaboxApi("running", list as never);
    expect((await cc("GET", userId, "/v1/cloud-computers/importable?provider=instabox")).body.machines.map((m: { providerId: string }) => m.providerId)).toEqual(["m_other"]);
    expect((await cc("POST", userId, "/v1/cloud-computers", { provider: "instabox", providerId: "m_test" })).status).toBe(409);

    const gone = instaboxApi("running");
    expect((await cc("DELETE", userId, `/v1/cloud-computers/${added.body.cloudComputer.cloudComputerId}`)).status).toBe(200);
    expect(calls(gone).some((c) => c.startsWith("DELETE"))).toBe(false);
    expect((await cc("GET", userId)).body.cloudComputers).toEqual([]);
  });

  it("wakes a sleeping machine before adding it, and adds nothing when the provider won't wake it", async () => {
    const userId = uid();
    await withInstaboxKey(userId);
    const list = { "GET /v1/machines?limit=200": [200, { machines: [{ id: "m_test", name: "codync-cloud-test", state: "suspended" }] }] } as const;
    const refused = { ...list, "POST /v1/machines/m_test/start": [402, { error: { code: "early_allowance_ended", message: "Pause another to use this one", retryable: false } }] } as const;
    instaboxApi("suspended", refused as never);
    const res = await cc("POST", userId, "/v1/cloud-computers", { provider: "instabox", providerId: "m_test", name: "codync-cloud-test" });
    expect(res.status).toBe(422);
    expect(res.body.error.message).toMatch(/as many machines as its plan allows/);
    expect((await cc("GET", userId)).body.cloudComputers).toEqual([]);

    const fetch = instaboxApi("suspended", list as never);
    expect((await cc("POST", userId, "/v1/cloud-computers", { provider: "instabox", providerId: "m_test", name: "codync-cloud-test" })).status).toBe(200);
    expect(calls(fetch)).toContain(`POST ${IBX}/v1/machines/m_test/start`);
  });

  it("adds a Boat sandbox with one command, which a key without exec can't run", async () => {
    const userId = uid();
    await withKey(userId);
    const list: Record<string, [number, unknown]> = {
      "/sandboxes?limit=200": [200, { ok: true, sandboxes: [{ id: "bx_old", name: "my box", state: "archived" }, { id: "bx_err", name: "broken", state: "error" }] }],
      "/sandboxes/bx_old/commands": [200, { ok: true, type: "command.finished", success: true, exitCode: 0, stdout: "", stderr: "", timedOut: false }],
    };
    boat("ready", list);
    expect((await cc("GET", userId, "/v1/cloud-computers/importable?provider=boat")).body).toEqual({ machines: [{ providerId: "bx_old", name: "my box", state: "stopped" }] });
    const fetch = boat("ready", list);
    const added = await cc("POST", userId, "/v1/cloud-computers", { provider: "boat", providerId: "bx_old", name: "my box" });
    expect(added.body.cloudComputer).toMatchObject({ provider: "boat", imported: true });
    const exec = fetch.mock.calls.find(([url]) => String(url).endsWith("/sandboxes/bx_old/commands"));
    expect(JSON.parse(exec![1]!.body as string)).toMatchObject({ command: "bash -s", timeoutSeconds: 60 });
    expect(calls(fetch).some((c) => c.startsWith("POST https://boat.dev/api/v1/sandboxes "))).toBe(false);

    // A key without exec: the setup is refused, so nothing is added (and no ticket left) and the app says why.
    const userB = uid();
    await withKey(userB);
    boat("ready", { ...list, "/sandboxes/bx_old/commands": forbidden("api_key_action_forbidden") });
    const refused = await cc("POST", userB, "/v1/cloud-computers", { provider: "boat", providerId: "bx_old", name: "my box" });
    expect(refused.status).toBe(422);
    expect((await env.DB.prepare("SELECT id FROM cloud_machines WHERE user_id = ?").bind(userB).all()).results).toEqual([]);
    expect((await env.DB.prepare("SELECT id FROM claims WHERE user_id = ?").bind(userB).all()).results).toEqual([]);

    // Deleted while its setup still runs: the ticket the setup holds can no longer claim it.
    boat("ready", list);
    const id = added.body.cloudComputer.cloudComputerId as string;
    const { claim_id } = (await env.DB.prepare("SELECT claim_id FROM cloud_machines WHERE id = ?").bind(id).first<{ claim_id: string }>())!;
    expect(await env.DB.prepare("SELECT id FROM claims WHERE id = ?").bind(claim_id).first()).not.toBeNull();
    expect((await cc("DELETE", userId, `/v1/cloud-computers/${id}`)).status).toBe(200);
    expect(await env.DB.prepare("SELECT id FROM claims WHERE id = ?").bind(claim_id).first()).toBeNull();
  });

  it("refuses an unknown provider", async () => {
    expect((await cc("GET", uid(), "/v1/cloud-computers/importable?provider=nimbus")).status).toBe(400);
  });
});

/** E2B stubbed: a running sandbox (paused once `paused`), a pause that answers 204, envd's stream ending with exit 0. */
function e2bApi(paused = false) {
  return spyFetch().mockImplementation(async (url, init) => {
    const { hostname, pathname } = new URL(String(url));
    const method = init?.method ?? "GET";
    if (hostname.endsWith(".e2b.app") && pathname === "/process.Process/Start") {
      const frame = (m: unknown, flags = 0) => {
        const json = new TextEncoder().encode(JSON.stringify(m));
        const out = new Uint8Array(5 + json.length);
        out[0] = flags;
        new DataView(out.buffer).setUint32(1, json.length);
        out.set(json, 5);
        return out;
      };
      const body = new Uint8Array([...frame({ event: { start: { pid: 7 } } }), ...frame({ event: { end: { exited: true } } }), ...frame({}, 2)]);
      return new Response(body, { headers: { "content-type": "application/connect+json" } });
    }
    if (pathname.endsWith("/pause") || pathname.endsWith("/timeout")) return new Response(null, { status: 204 });
    if (method === "GET" && pathname.startsWith("/v2/sandboxes")) return Response.json([]);
    const sandbox = { sandboxID: "sb_test", envdAccessToken: "envd-token" };
    if (method === "GET") return Response.json({ ...sandbox, state: paused ? "paused" : "running" });
    return Response.json(sandbox, { status: 201 });
  });
}

describe("a cloud computer on E2B", () => {
  it("takes the key in X-API-Key, is set up through envd with the sandbox's token, sleeps as a pause and is kept awake", async () => {
    const userId = uid();
    let fetch = e2bApi();
    await cc("GET", userId);
    const saved = await cc("PUT", userId, "/v1/cloud-credentials/e2b", { key: E2B_KEY });
    expect(saved.body.credential).toMatchObject({ hint: "e2b_…0a0a", problem: null });
    const [, init] = fetch.mock.calls[0]!;
    expect((init!.headers as Record<string, string>)["X-API-Key"]).toBe(E2B_KEY);
    expect((init!.headers as Record<string, string>).authorization).toBeUndefined();

    fetch = e2bApi();
    const created = await cc("POST", userId, "/v1/cloud-computers", { provider: "e2b" });
    expect(created.body.cloudComputer).toMatchObject({ provider: "e2b", providerName: "E2B", state: "running", imported: false });
    fetch = e2bApi();
    await cc("GET", userId);
    const exec = fetch.mock.calls.find(([url]) => String(url).includes(".e2b.app/process.Process/Start"))!;
    expect(String(exec[0])).toBe("https://49983-sb_test.e2b.app/process.Process/Start");
    const headers = exec[1]!.headers as Record<string, string>;
    expect(headers["x-access-token"]).toBe("envd-token");
    // The key never goes to the sandbox.
    expect(Object.values(headers)).not.toContain(E2B_KEY);
    const [message] = connectMessages(exec[1]!.body as Uint8Array) as [{ process: { args: string[] } }];
    const script = message.process.args[1]!;
    const ticket = JSON.parse(atob(/printf %s '([A-Za-z0-9+/=]+)' \| base64 -d > '\.codync\/managed\.json'/.exec(script)![1]!));
    expect(ticket).toMatchObject({ userId });
    // The key kept no problem from the envd call.
    expect((await cc("GET", userId)).body.providers.find((p: { provider: string }) => p.provider === "e2b").credential.problem).toBeNull();

    const host = await newHost();
    expect((await hostClaim(host, ticket)).status).toBe(200);
    fetch = e2bApi();
    await keepAwake(env, Date.now());
    expect(calls(fetch)).toEqual([`POST ${E2B}/sandboxes/sb_test/timeout`]);
    fetch = e2bApi();
    expect((await call("POST", "/v1/host/sleep", { key: host.sign, body: { wakeAt: null } })).status).toBe(200);
    expect(calls(fetch)).toContain(`POST ${E2B}/sandboxes/sb_test/pause`);
    fetch = e2bApi(true);
    expect((await wake(env, host.cid, Date.now() + 5 * 60_000)).result).toBe("started");
    expect(calls(fetch)).toContain(`POST ${E2B}/v2/sandboxes/sb_test/connect`);
    fetch = e2bApi();
    await keepAwake(env, Date.now());
  });
});

describe("Add to the network for a cloud computer", () => {
  it("carries an invite sealed by another computer of the account to it, and lets one that failed be sent again", async () => {
    const userId = uid();
    await withInstaboxKey(userId);
    const fetch = instaboxApi("running");
    await cc("POST", userId, "/v1/cloud-computers", { provider: "instabox" });
    await cc("GET", userId);
    const cloud = await newHost();
    expect((await hostClaim(cloud, instaboxTicket(fetch))).status).toBe(200);
    // Another computer of the account (the user's Mac, in a network).
    const mac = await newHost();
    await env.DB.prepare("UPDATE computers SET owner_user_id = ? WHERE id = ?").bind(userId, mac.cid).run();
    instaboxApi("running");
    const state = async (host: typeof mac) => (await call("GET", "/v1/host/state", { key: host.sign })).body;

    const send = (body: unknown, key = mac.sign) => call("POST", "/v1/host/network-invites", { key, body });
    expect((await send({ computerId: cloud.cid, network: "net_1", sealed: "c2VhbGVk" })).body).toEqual({ sent: true });
    expect((await send({ computerId: cloud.cid, network: "net_1", sealed: "c2VhbGVk" })).body).toEqual({ sent: false });
    // Only to the same account's cloud computers.
    expect((await send({ computerId: mac.cid, network: "net_1", sealed: "x" })).status).toBe(404);
    expect((await send({ computerId: cloud.cid, network: "net 1", sealed: "x" })).status).toBe(400);
    // Only from one of the user's own computers.
    expect((await send({ computerId: cloud.cid, network: "net_2", sealed: "x" }, cloud.sign)).status).toBe(403);

    const [invite] = (await state(cloud)).networkInvites;
    expect(invite).toEqual({ inviteId: expect.stringMatching(/^ni_/), sealed: "c2VhbGVk" });
    const done = (id: string, outcome: string, key = cloud.sign) => call("POST", `/v1/host/network-invites/${id}`, { key, body: { outcome } });
    expect((await done(invite.inviteId, "joined", mac.sign)).status).toBe(404);
    expect((await done(invite.inviteId, "failed")).status).toBe(200);
    expect((await send({ computerId: cloud.cid, network: "net_1", sealed: "c2VhbGVk" })).body).toEqual({ sent: true });
    const [again] = (await state(cloud)).networkInvites;
    expect((await done(again.inviteId, "joined")).status).toBe(200);
    expect((await state(cloud)).networkInvites).toBeUndefined();
    // Once used, it can be sent again (after the cloud computer left the network, say).
    expect((await send({ computerId: cloud.cid, network: "net_1", sealed: "c2VhbGVk" })).body).toEqual({ sent: true });
  });
});
