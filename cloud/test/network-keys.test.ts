// Which computers of a codync-network are the user's own (routes/network-keys.ts).

import { describe, expect, it } from "vitest";
import { call, clerkToken, env, hostSocket, newHost, type TestHost } from "./helpers";

const A = "a".repeat(64);
const B = "b".repeat(64);
const C = "c".repeat(64);

const own = (host: TestHost, user: string | null) => env.DB.prepare("UPDATE computers SET owner_user_id = ? WHERE id = ?").bind(user, host.cid).run();
const account = (user: string) =>
  env.DB.prepare("INSERT OR IGNORE INTO accounts(user_id, status, created_at) VALUES (?, 'active', 1)").bind(user).run();
const send = (host: TestHost, keys: unknown) => call("POST", "/v1/host/network-keys", { key: host.sign, body: { keys } });
const listed = async (host: TestHost) => (await call("GET", "/v1/host/state", { key: host.sign })).body.networkKeys;

describe("network keys", () => {
  it("list the account's other computers, and nobody else's", async () => {
    await account("nk_1");
    await account("nk_2");
    const [mac, desk, stranger] = [await newHost(), await newHost(), await newHost()];
    await own(mac, "nk_1");
    await own(desk, "nk_1");
    await own(stranger, "nk_2");
    expect((await send(mac, [A])).status).toBe(200);
    expect((await send(desk, [C, B, B])).status).toBe(200);
    expect((await send(stranger, ["d".repeat(64)])).status).toBe(200);
    expect(await listed(mac)).toEqual({ mine: [A], account: [B, C] });
    expect(await listed(desk)).toEqual({ mine: [B, C], account: [A] });
    expect((await listed(stranger)).account).toEqual([]);
    // All of them at once: one that left its network is gone.
    await send(desk, [B]);
    expect((await listed(mac)).account).toEqual([B]);
  });

  it("go with the account", async () => {
    await account("nk_3");
    const [mac, desk] = [await newHost(), await newHost()];
    await own(mac, "nk_3");
    await send(mac, [A]);
    await send(desk, [B]);
    expect((await listed(desk)).account).toEqual([]);
    expect((await listed(mac)).account).toEqual([]);
    await own(desk, "nk_3");
    expect((await listed(mac)).account).toEqual([B]);
    expect((await call("POST", "/v1/host/unclaim", { key: desk.sign, body: {} })).status).toBe(200);
    expect((await listed(mac)).account).toEqual([]);
    expect(await listed(desk)).toEqual({ mine: [B], account: [] });
    // A deleted account has no computers, also while its rows are still there.
    await own(desk, "nk_3");
    await env.DB.prepare("UPDATE accounts SET status = 'deleted' WHERE user_id = 'nk_3'").run();
    expect((await listed(mac)).account).toEqual([]);
  });

  it("tell the account's other computers of a change, once", async () => {
    await account("nk_4");
    const [mac, desk] = [await newHost(), await newHost()];
    await own(mac, "nk_4");
    await own(desk, "nk_4");
    const socket = await hostSocket(mac);
    const told = () => socket.msgs.filter((m) => m.t === "cloud.changed").length;
    const before = told();
    await send(desk, [B]);
    await expect.poll(told).toBe(before + 1);
    await send(desk, [B]);
    await call("POST", "/v1/host/unclaim", { key: desk.sign, body: {} });
    await expect.poll(told).toBe(before + 2);
  });

  it("are public keys, not too many", async () => {
    const mac = await newHost();
    for (const keys of [undefined, "x", ["x"], [A.toUpperCase()], Array.from({ length: 33 }, (_, i) => i.toString(16).padStart(64, "0"))]) {
      expect((await send(mac, keys)).status).toBe(400);
    }
    expect((await call("POST", "/v1/host/network-keys", { token: await clerkToken("nk_5"), body: { keys: [] } })).status).toBe(401);
  });
});
