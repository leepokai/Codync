// Codync Cloud on boxd (stubbed): an API that answers every call with HTTP 200 and says how it went after its messages,
// and machines that start with a public address, closed before they get their setup.

import { describe, expect, it } from "vitest";
import { wake } from "../src/cloud-machines";
import { call, env, newHost } from "./helpers";
import { BOXD_KEY, boxdAnswer, boxdApi, boxdTicket, cc, hostClaim, rpcs, uid, withBoxdKey } from "./cloud-helpers";

const PATH = "/v1/cloud-credentials/boxd";
const OTHER_KEY = `bxd_${"b2".repeat(21)}Y`;

const row = (userId: string) => env.DB.prepare("SELECT * FROM cloud_machines WHERE user_id = ?").bind(userId).first<{ setup_at: number | null; state: string }>();
const credential = async (userId: string) => (await cc("GET", userId)).body.providers.find((p: { provider: string }) => p.provider === "boxd").credential;
const gone = () => boxdAnswer(5, "VM not found (region fra)");
const rejected = () => boxdAnswer(16, "API key not recognized");

/** A user with a boxd key and a cloud computer whose host has claimed it. */
async function computer() {
  const userId = uid();
  await withBoxdKey(userId);
  boxdApi();
  const id = (await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" })).body.cloudComputer.cloudComputerId as string;
  const fetch = boxdApi();
  await cc("GET", userId);
  const host = await newHost();
  expect((await hostClaim(host, boxdTicket(fetch))).status).toBe(200);
  return { userId, id, host };
}

describe("a boxd key", () => {
  it("is kept once boxd takes it, and refused though the refusal comes with HTTP 200", async () => {
    const userId = uid();
    const fetch = boxdApi();
    expect((await cc("PUT", userId, PATH, { key: "bxd_short" })).body.error.message).toBe("That doesn't look like an API key from this provider.");
    expect(fetch).not.toHaveBeenCalled();
    boxdApi("running", { Whoami: rejected });
    expect((await cc("PUT", userId, PATH, { key: BOXD_KEY })).body.error.message).toBe("This key wasn't accepted. It may have been revoked.");
    expect(await credential(userId)).toBeNull();
    const taken = boxdApi();
    expect((await cc("PUT", userId, PATH, { key: BOXD_KEY })).body.credential).toMatchObject({ hint: "bxd_…1a1Z", problem: null });
    expect(rpcs(taken)).toEqual(["Whoami"]);
  });

  it("isn't kept on an answer that was cut off", async () => {
    const userId = uid();
    boxdApi("running", { Whoami: () => new Response(new Uint8Array([0x80, 0, 0, 0, 16, 103]), { headers: { "content-type": "application/grpc-web+proto" } }) });
    expect((await cc("PUT", userId, PATH, { key: BOXD_KEY })).body.error.code).toBe("providerUnavailable");
    expect(await credential(userId)).toBeNull();
  });

  it("is replaced only by one that reaches the computer, or once the computer is gone at boxd", async () => {
    const { userId, id } = await computer();
    boxdApi("running", { GetVm: (key) => (key === BOXD_KEY ? undefined : gone()) });
    expect((await cc("PUT", userId, PATH, { key: OTHER_KEY })).body.error.message).toBe("This key can't reach your cloud computer.");

    // Deleted at boxd: neither key finds it, so nothing is lost and the new one lets the user delete it here.
    boxdApi("running", { GetVm: gone, DestroyVm: gone });
    expect((await cc("PUT", userId, PATH, { key: OTHER_KEY })).body.credential.hint).toBe("bxd_…2b2Y");
    expect((await cc("DELETE", userId, `/v1/cloud-computers/${id}`)).status).toBe(200);
    expect((await cc("GET", userId)).body.cloudComputers).toEqual([]);
  });

  it("keeps showing a plan's limit though reads still work, until a machine can be made", async () => {
    const userId = uid();
    await withBoxdKey(userId);
    const full = { CreateVm: () => boxdAnswer(8, "You already have 2 machines, the most without a payment method.") };
    boxdApi("running", full);
    expect((await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" })).body.error.message).toMatch(/as many machines as its plan allows/);
    await cc("GET", userId, "/v1/cloud-computers/importable?provider=boxd");
    expect((await credential(userId)).problem).toMatch(/as many machines as its plan allows/);
    boxdApi();
    expect((await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" })).status).toBe(200);
    expect((await credential(userId)).problem).toBeNull();
  });
});

describe("a cloud computer on boxd", () => {
  it("is closed to the public before its setup, hibernates and wakes, and is destroyed when deleted", async () => {
    const userId = uid();
    await withBoxdKey(userId);
    const create = boxdApi();
    const created = await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" });
    expect(created.body.cloudComputer).toMatchObject({ provider: "boxd", providerName: "boxd", region: "EU", state: "running", snapshots: false });
    expect(rpcs(create)).toEqual(["CreateVm"]);

    const ready = boxdApi();
    await cc("GET", userId);
    expect(rpcs(ready)).toEqual(["GetVm", "SetProxyAuth", "Exec"]);
    const host = await newHost();
    expect((await hostClaim(host, boxdTicket(ready))).status).toBe(200);

    const sleeping = boxdApi();
    expect((await call("POST", "/v1/host/sleep", { key: host.sign, body: { wakeAt: null } })).status).toBe(200);
    expect(rpcs(sleeping)).toEqual(["HibernateVm"]);
    const asleep = boxdApi("hibernated");
    expect((await wake(env, host.cid, Date.now())).result).toBe("started");
    expect(rpcs(asleep)).toEqual(["GetVm", "WakeVm"]);

    const deleting = boxdApi();
    expect((await cc("DELETE", userId, `/v1/cloud-computers/${created.body.cloudComputer.cloudComputerId}`)).status).toBe(200);
    expect(rpcs(deleting)).toEqual(["DestroyVm"]);
  });

  it("gets no setup while its address can't be closed, and is tried again", async () => {
    const userId = uid();
    await withBoxdKey(userId);
    boxdApi();
    await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd" });
    const open = boxdApi("running", { SetProxyAuth: () => boxdAnswer(14, "try again") });
    await cc("GET", userId);
    expect(rpcs(open)).toEqual(["GetVm", "SetProxyAuth"]);
    expect((await row(userId))!.setup_at).toBeNull();
    const closed = boxdApi();
    await cc("GET", userId);
    expect(rpcs(closed)).toEqual(["GetVm", "SetProxyAuth", "Exec"]);
    expect((await row(userId))!.setup_at).toEqual(expect.any(Number));
  });

  it("can be one already in the account, whose address keeps its owner's setting and which stays there when deleted", async () => {
    const userId = uid();
    await withBoxdKey(userId);
    boxdApi("hibernated");
    expect((await cc("GET", userId, "/v1/cloud-computers/importable?provider=boxd")).body).toEqual({ machines: [{ providerId: "vm-test", name: "codync-test", state: "stopped" }] });
    const fetch = boxdApi();
    const added = await cc("POST", userId, "/v1/cloud-computers", { provider: "boxd", providerId: "vm-test", name: "codync-test" });
    expect(added.body.cloudComputer).toMatchObject({ provider: "boxd", imported: true, state: "running" });
    expect(rpcs(fetch)).toEqual(["GetVm", "GetVm", "Exec"]);
    const removing = boxdApi();
    expect((await cc("DELETE", userId, `/v1/cloud-computers/${added.body.cloudComputer.cloudComputerId}`)).status).toBe(200);
    expect(rpcs(removing)).toEqual([]);
  });
});
