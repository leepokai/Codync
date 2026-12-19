// The daily cleanup of dev accounts nobody used for 30 days: what counts as use, what is never touched, and the switch.

import { createScheduledController } from "cloudflare:test";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { deletionAllowed, idleAccounts, MAX_DELETIONS, verdict, type ClerkAccount, type IdleReport } from "../src/idle-accounts";
import worker from "../src/index";
import { call, clerkToken, deliverClerk, env, newHost } from "./helpers";
import * as ref from "./ref";

const DAY = 86_400_000;
const now = Date.now();
const KEY = "sk_test_x";

const account = (id: string, daysAgo: number, o: Partial<ClerkAccount> & { email?: string } = {}): ClerkAccount => ({
  id,
  email_addresses: [{ email_address: o.email ?? `${id}@example.com` }],
  created_at: now - daysAgo * DAY,
  last_sign_in_at: null,
  last_active_at: null,
  ...o,
});

/** Stands in for Clerk: `fresh` is what a user reads as right before its deletion; returns the requests made. */
function clerk(users: ClerkAccount[], o: { environment?: string; domains?: string[]; listStatus?: number; fresh?: Record<string, ClerkAccount>; failDelete?: string } = {}) {
  const spy = vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const url = new URL(String(input));
    const id = /^\/v1\/users\/(.+)$/.exec(url.pathname)?.[1];
    if (init?.method === "DELETE") return Response.json({}, { status: id === o.failDelete ? 500 : 200 });
    if (id) return Response.json(o.fresh?.[id] ?? users.find((u) => u.id === id));
    if (url.pathname === "/v1/instance") return Response.json({ environment_type: o.environment ?? "development" });
    if (url.pathname === "/v1/domains") return Response.json({ data: (o.domains ?? [env.CLERK_ISSUER]).map((frontend_api_url) => ({ frontend_api_url })) });
    const offset = Number(url.searchParams.get("offset"));
    return Response.json(users.slice(offset, offset + 100), { status: offset > 0 ? (o.listStatus ?? 200) : 200 });
  });
  const deletes = () => spy.mock.calls.filter(([, init]) => init?.method === "DELETE").map(([url]) => String(url).split("/").pop());
  return { spy, deletes };
}

const run = (mode: IdleReport["mode"], DB: Pick<D1Database, "prepare"> = env.DB) => idleAccounts({ DB, CLERK_ISSUER: env.CLERK_ISSUER, CLERK_SECRET_KEY: KEY, IDLE_ACCOUNTS_DELETE_FROM: "2026-01-01T00:00Z" }, mode, now);

beforeEach(async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  await env.DB.prepare("INSERT OR IGNORE INTO accounts(user_id, created_at) VALUES ('user_other', 1)").run();
});
afterEach(() => vi.restoreAllMocks());

describe("what counts as use", () => {
  it("is idle from exactly 30 days after the last use", () => {
    expect(verdict(account("a", 30), undefined, now)).toBe("idle");
    expect(verdict({ ...account("a", 30), created_at: now - 30 * DAY + 1 }, undefined, now)).toBe("active");
    expect(verdict(account("a", 90, { last_sign_in_at: now - 29 * DAY }), undefined, now)).toBe("active");
  });

  it("gives Clerk's day-old activity time a day more", () => {
    expect(verdict(account("a", 90, { last_active_at: now - 30.5 * DAY }), undefined, now)).toBe("active");
    expect(verdict(account("a", 90, { last_active_at: now - 31 * DAY }), undefined, now)).toBe("idle");
  });

  it("counts use of the dev cloud Clerk knows nothing of", () => {
    const old = account("a", 90);
    expect(verdict(old, { user_id: "a", at: now - 2 * DAY, online: 0 }, now)).toBe("active");
    expect(verdict(old, { user_id: "a", at: now - 60 * DAY, online: 1 }, now)).toBe("active");
    expect(verdict(old, { user_id: "a", at: now - 60 * DAY, online: 0 }, now)).toBe("idle");
  });

  it("keeps marked and test accounts however idle, and one whose times are missing", () => {
    expect(verdict(account("a", 90, { private_metadata: { keep: true } }), undefined, now)).toBe("marked");
    expect(verdict(account("a", 90, { email: "cloud-e2e+clerk_test@example.com" }), undefined, now)).toBe("test");
    expect(verdict({ ...account("a", 90), created_at: undefined as unknown as number }, undefined, now)).toBe("active");
  });
});

it("allows deletion from its set minute, never without a proper time", () => {
  const at = Date.parse("2027-01-18T08:10:00Z");
  expect(deletionAllowed("2027-01-18T08:10Z", at)).toBe(true);
  expect(deletionAllowed("2027-01-18T08:10Z", at - 1)).toBe(false);
  for (const bad of [undefined, "", "delete", "1", "2026-01-01", "2026-13-45T00:00Z", "2026-02-30T08:10Z", "2026-04-31T08:10Z", "2026-01-01T24:00Z"]) expect(deletionAllowed(bad, at)).toBe(false);
});

describe("a run", () => {
  it("reads every kind of use from the cloud's database", async () => {
    const users = ["host", "online", "device", "app", "assistant", "audit", "idle"].map((n) => `user_${n}_${crypto.randomUUID()}`);
    const [host, online, device, app, assistant, audit] = users;
    const old = now - 60 * DAY;
    const recent = now - 5 * DAY;
    const computer = (owner: string, seen: number, isOnline: number) =>
      env.DB.prepare(
        "INSERT INTO computers(id, sign_pub, box_pub, owner_user_id, name, platform, version, online, last_seen_at, created_at, updated_at) VALUES (?1, ?1, 'b', ?2, 'Mac', 'macos', '2', ?3, ?4, ?5, ?5)",
      ).bind(crypto.randomUUID(), owner, isOnline, seen, old);
    const phone = (owner: string, used: number, appSeen: number | null) =>
      env.DB.prepare("INSERT INTO devices(id, owner_user_id, sign_pub, name, platform, created_at, last_used_at, app_seen_at) VALUES (?1, ?2, ?1, 'P', 'ios', ?3, ?4, ?5)")
        .bind(crypto.randomUUID(), owner, old, used, appSeen);
    await env.DB.batch([
      ...users.map((u) => env.DB.prepare("INSERT INTO accounts(user_id, created_at) VALUES (?, ?)").bind(u, old)),
      computer(host!, recent, 0),
      computer(online!, old, 1),
      phone(device!, recent, null),
      phone(app!, old, recent),
      env.DB.prepare("INSERT INTO assistant_clients(owner_user_id, client_id, address, label, created_at, last_seen_at) VALUES (?, 'c', 'a', 'l', ?, ?)").bind(assistant, old, recent),
      env.DB.prepare("INSERT INTO audit_events(actor, action, result, created_at) VALUES (?, 'x', 'ok', ?)").bind(audit, recent),
    ]);
    clerk(users.map((u) => account(u, 60)));
    const report = await run("report");
    expect(report.idle).toEqual([users.at(-1)]);
    expect(report.kept.active).toBe(6);
  });

  it("only lists unless told to delete, and never prints an email", async () => {
    const c = clerk([account("user_idle", 60), account("user_new", 1)]);
    const report = await run("report");
    expect(report).toMatchObject({ mode: "report", total: 2, idle: ["user_idle"], deleted: [] });
    expect(JSON.stringify(report)).not.toContain("@");
    expect(c.deletes()).toEqual([]);
  });

  it("keeps someone who came back, and goes on past one that fails", async () => {
    const users = ["user_back", "user_stuck", "user_gone"].map((id) => account(id, 60));
    const c = clerk(users, { fresh: { user_back: account("user_back", 60, { last_sign_in_at: now }) }, failDelete: "user_stuck" });
    expect(await run("delete")).toMatchObject({ cameBack: ["user_back"], failed: ["user_stuck"], deleted: ["user_gone"] });
    expect(c.deletes()).toEqual(["user_stuck", "user_gone"]);
  });

  it("stops at its limit and leaves the rest for the next run", async () => {
    const c = clerk(Array.from({ length: MAX_DELETIONS + 3 }, (_, i) => account(`user_${i}`, 60)));
    expect((await run("delete")).waiting).toBe(3);
    expect(c.deletes()).toHaveLength(MAX_DELETIONS);
  });

  it("sends nothing with a production key, and deletes nothing in a production instance", async () => {
    const c = clerk([account("user_idle", 60)], { environment: "production" });
    for (const CLERK_SECRET_KEY of ["sk_live_x", "", undefined]) {
      await expect(idleAccounts({ DB: env.DB, CLERK_ISSUER: env.CLERK_ISSUER, CLERK_SECRET_KEY }, "delete", now)).rejects.toThrow("sk_test_");
    }
    expect(c.spy).not.toHaveBeenCalled();
    await expect(run("delete")).rejects.toThrow("not Clerk's development instance");
    expect(c.deletes()).toEqual([]);
  });

  it("deletes nothing with the key of another development instance, whose users this cloud's database doesn't know", async () => {
    for (const domains of [["https://other-1.clerk.accounts.dev"], []]) {
      const c = clerk([account("user_idle", 60)], { domains });
      await expect(run("delete")).rejects.toThrow("not for this cloud's Clerk instance");
      expect(c.deletes()).toEqual([]);
      vi.restoreAllMocks();
    }
  });

  it("deletes nothing when the accounts or their use can't be read in full", async () => {
    const c = clerk(Array.from({ length: 150 }, (_, i) => account(`user_${i}`, 60)), { listStatus: 500 });
    await expect(run("delete")).rejects.toThrow("Clerk GET /users: 500");
    vi.restoreAllMocks();
    const d = clerk([account("user_idle", 60)]);
    const db = (all: () => Promise<unknown>) => ({ prepare: () => ({ all }) }) as unknown as D1Database;
    await expect(run("delete", db(async () => { throw new Error("D1 down"); }))).rejects.toThrow("D1 down");
    await expect(run("delete", db(async () => ({ results: [] })))).rejects.toThrow("no accounts");
    expect([...c.deletes(), ...d.deletes()]).toEqual([]);
  });
});

describe("the daily cron", () => {
  const cron = (IDLE_ACCOUNTS?: string, IDLE_ACCOUNTS_DELETE_FROM?: string) =>
    worker.scheduled(createScheduledController({ cron: "40 3 * * *" }), { ...env, CLERK_SECRET_KEY: KEY, IDLE_ACCOUNTS, IDLE_ACCOUNTS_DELETE_FROM });

  it("deletes only when switched on and once the set time has come, and leaves each run's report in the database", async () => {
    const c = clerk([account("user_idle", 60)]);
    await cron(env.IDLE_ACCOUNTS, "2026-01-01T00:00Z");
    await cron("delete", "2999-01-01T00:00Z");
    await cron("delete", "");
    expect(c.deletes()).toEqual([]);
    await cron("delete", "2026-01-01T00:00Z");
    expect(c.deletes()).toEqual(["user_idle"]);
    const { results } = await env.DB.prepare("SELECT result FROM audit_events WHERE action = 'accounts.idle' ORDER BY id").all<{ result: string }>();
    expect(results.map((r) => (JSON.parse(r.result) as IdleReport).mode)).toEqual(["report", "report", "report", "delete"]);
  });
});

it("lets a deleted account's owner start over with the same device and computer", async () => {
  const key = ref.signKey();
  const host = await newHost();
  const join = async (sub: string) => {
    const token = await clerkToken(sub);
    const device = await call("POST", "/v1/devices", { token, key, body: { name: "Phone", platform: "ios" } });
    const { claimId, nonce } = (await call("POST", "/v1/claims", { token, body: {} })).body;
    const boxKey = ref.b64url(host.box.pub);
    const sig = ref.b64url(ref.sign(host.sign, ref.enc.encode(ref.claimCanonical(claimId, nonce, sub, host.cid, boxKey))));
    const body = { signKey: ref.b64url(host.sign.pub), boxKey, sig, computerId: host.cid, name: "Mac", platform: "macos", version: "2" };
    return [device.status, (await call("POST", `/v1/claims/${claimId}/complete`, { token, body })).status];
  };
  expect(await join("user_before")).toEqual([200, 200]);
  expect((await deliverClerk("msg_idle", { type: "user.deleted", data: { id: "user_before" } })).status).toBe(200);
  expect(await join("user_after")).toEqual([200, 200]);
});
