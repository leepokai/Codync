// Codync Cloud on boxd (stubbed): gRPC-Web calls with the key as the bearer, an isolated machine that gets its claim
// ticket once it runs (boxd takes nothing at create), and sleep as a hibernate.

import { describe, expect, it } from "vitest";
import { decode, frames, grpcWebAnswer, type ProtoMessage, text } from "../machines/src/grpc-web";
import { boxd } from "../machines/src";
import { providerSend, saveCredential } from "../src/cloud-credentials";
import { wake } from "../src/cloud-machines";
import { call, env, newHost } from "./helpers";
import { calls, cc, hostClaim, spyFetch, uid } from "./cloud-helpers";

const API = "https://boxd.sh:9443/boxd.api.v1.BoxdApi";
const PATH = "/v1/cloud-credentials/boxd";
const ID = "vm-test-0001";
/** The boxd key test users bring (`bxd_` and 43 letters and digits). */
const KEY = `bxd_${"Ab3".repeat(14)}c`;

/** A gRPC-Web answer: these messages, then the trailer with `status`. */
function grpcWeb(status: number, message: string, ...msgs: ProtoMessage[]) {
  const trailer = new TextEncoder().encode(`grpc-status: ${status}\r\ngrpc-message: ${encodeURIComponent(message)}\r\n`);
  const head = new Uint8Array(5 + trailer.length);
  head[0] = 0x80;
  new DataView(head.buffer).setUint32(1, trailer.length);
  head.set(trailer, 5);
  const data = msgs.length ? frames(...msgs) : new Uint8Array();
  const body = new Uint8Array(data.length + head.length);
  body.set(data);
  body.set(head, data.length);
  return new Response(body, { headers: { "content-type": "application/grpc-web+proto" } });
}

/** Stubs boxd: `answers` by RPC first; then a machine in `state` for reads and creates, an exec that exits 0, and an
 * empty answer for every other call. */
function boxdApi(state = "running", answers: Record<string, () => Response> = {}) {
  return spyFetch().mockImplementation(async (url) => {
    const rpc = String(url).split("/").pop()!;
    if (answers[rpc]) return answers[rpc]();
    const vm = { 1: ID, 2: "codync-test", 5: state };
    if (rpc === "GetVm") return grpcWeb(0, "", vm);
    if (rpc === "CreateVm") return grpcWeb(0, "", { 1: ID, 2: "codync-test", 6: state, 9: vm });
    if (rpc === "Whoami") return grpcWeb(0, "", { 1: "usr_1" });
    return grpcWeb(0, "", {});
  });
}

/** The messages a call sent, read. */
const sentTo = (spy: ReturnType<typeof boxdApi>, rpc: string) => {
  const [, init] = spy.mock.calls.find(([url]) => String(url).endsWith(`/${rpc}`))!;
  return grpcWebAnswer(init!.body as Uint8Array, new Headers()).messages.map(decode);
};

/** The claim ticket the setup exec writes to `.codync/managed.json`. */
function ticketOf(spy: ReturnType<typeof boxdApi>) {
  const stdin = text(sentTo(spy, "Exec")[1]!, 1);
  const b64 = /printf %s '([A-Za-z0-9+/=]+)' \| base64 -d > '\.codync\/managed\.json'/.exec(stdin)![1]!;
  return JSON.parse(new TextDecoder().decode(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))));
}

describe("a boxd key", () => {
  it("is kept once boxd takes it, sent as the bearer of a gRPC-Web call", async () => {
    const userId = uid();
    const fetch = boxdApi();
    expect((await cc("PUT", userId, PATH, { key: "boat_live_test9abc" })).body.error.message).toBe("That doesn't look like an API key from this provider.");
    expect(fetch).not.toHaveBeenCalled();

    const saved = await cc("PUT", userId, PATH, { key: KEY });
    expect(saved.body).toEqual({ credential: { hint: "bxd_…Ab3c", problem: null, blocking: false, updatedAt: expect.any(Number) } });
    expect(calls(fetch)).toEqual([`POST ${API}/Whoami`]);
    expect(fetch.mock.calls[0]![1]!.headers).toMatchObject({ authorization: `Bearer ${KEY}`, "content-type": "application/grpc-web+proto" });

    // A refusal before any message comes in the headers only.
    spyFetch().mockImplementation(async () => new Response(null, { headers: { "content-type": "application/grpc-web+proto", "grpc-status": "16", "grpc-message": "API%20key%20not%20recognized" } }));
    expect((await cc("PUT", uid(), PATH, { key: KEY })).body.error.message).toBe("This key wasn't accepted. It may have been revoked.");
  });
});

describe("a cloud computer on boxd", () => {
  it("is made isolated, gets its claim ticket once it runs, then sleeps as a hibernate and wakes", async () => {
    const userId = uid();
    await cc("GET", userId);
    await saveCredential(env, userId, "boxd", KEY, Date.now());
    const create = boxdApi("pending");
    const created = await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" });
    expect(created.body.cloudComputer).toMatchObject({ provider: "boxd", providerName: "boxd", region: "EU", state: "starting", snapshots: false });
    expect(calls(create)).toEqual([`POST ${API}/CreateVm`]);
    const [made] = sentTo(create, "CreateVm");
    expect(made!.get(12)).toEqual([1]);
    expect(text(made!, 1)).toMatch(/^codync-/);

    // Running: one exec writes the ticket and starts the setup; later reads leave it be.
    const ready = boxdApi("running");
    expect((await cc("GET", userId)).body.cloudComputers[0].state).toBe("running");
    expect(calls(ready)).toEqual([`POST ${API}/GetVm`, `POST ${API}/Exec`]);
    const [start] = sentTo(ready, "Exec");
    expect([text(start!, 4), text(start!, 5)]).toEqual(["bash -s", ID]);
    const ticket = ticketOf(ready);
    expect(ticket).toMatchObject({ userId, approval: "auto" });
    await cc("GET", userId);
    expect(calls(ready).filter((c) => c.endsWith("/Exec"))).toHaveLength(1);

    const host = await newHost();
    expect((await hostClaim(host, ticket)).status).toBe(200);
    const sleeping = boxdApi("running");
    expect((await call("POST", "/v1/host/sleep", { key: host.sign, body: { wakeAt: null } })).status).toBe(200);
    expect(calls(sleeping)).toEqual([`POST ${API}/HibernateVm`]);
    expect(text(sentTo(sleeping, "HibernateVm")[0]!, 1)).toBe(ID);

    const hibernated = boxdApi("hibernated");
    expect((await wake(env, host.cid, Date.now())).result).toBe("started");
    expect(calls(hibernated)).toEqual([`POST ${API}/GetVm`, `POST ${API}/WakeVm`]);
    expect((await env.DB.prepare("SELECT state FROM cloud_machines WHERE user_id = ?").bind(userId).first<{ state: string }>())!.state).toBe("starting");

    const gone = boxdApi("running", { DestroyVm: () => grpcWeb(5, "VM not found (region fra)") });
    expect((await cc("DELETE", userId, `/v1/cloud-computers/${created.body.cloudComputer.cloudComputerId}`)).status).toBe(200);
    expect(calls(gone)).toContain(`POST ${API}/DestroyVm`);
  });

  it("keeps the org's machine limit on the key through reads, until a create works", async () => {
    const userId = uid();
    await cc("GET", userId);
    await saveCredential(env, userId, "boxd", KEY, Date.now());
    const problem = async () => (await env.DB.prepare("SELECT problem FROM cloud_credentials WHERE user_id = ?").bind(userId).first<{ problem: string | null }>())!.problem;
    boxdApi("running", { CreateVm: () => grpcWeb(8, "machine limit reached for org") });
    expect((await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" })).status).not.toBe(200);
    expect(await problem()).toBe("machineLimit");
    // Every gRPC call is a POST: a read that works says nothing about the limit.
    boxdApi("running");
    expect(boxd.machine(await providerSend(env, userId, "boxd", boxd.get(ID)))).toMatchObject({ ok: true });
    expect(await problem()).toBe("machineLimit");
    expect((await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" })).status).toBe(200);
    expect(await problem()).toBeNull();
  });

  it("is set up again on a later read when its first exec failed", async () => {
    const userId = uid();
    await cc("GET", userId);
    await saveCredential(env, userId, "boxd", KEY, Date.now());
    boxdApi("pending");
    await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" });
    const failing = boxdApi("running", { Exec: () => grpcWeb(0, "", { 1: new TextEncoder().encode("no"), 10: true }, { 6: 1 }) });
    await cc("GET", userId);
    expect(calls(failing).filter((c) => c.endsWith("/Exec"))).toHaveLength(1);
    const row = () => env.DB.prepare("SELECT setup_at FROM cloud_machines WHERE user_id = ?").bind(userId).first<{ setup_at: number | null }>();
    expect((await row())!.setup_at).toBeNull();
    boxdApi("running");
    await cc("GET", userId);
    expect((await row())!.setup_at).toEqual(expect.any(Number));
  });
});
