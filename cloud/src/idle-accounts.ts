// Deletes the accounts of the Clerk *development* instance nobody used for 30 days (docs/guides/dev-app.md, "Idle dev
// accounts"; the promise to their owners is in CONTRIBUTING.md). The instance holds 100 users at most, so abandoned
// ones keep CI and new contributors out. Run daily by the dev Worker's cron (wrangler.toml `[env.dev]`) and by hand
// with tools/idle-accounts.mjs. Deleting a Clerk user sends `user.deleted`, whose webhook (routes/webhooks.ts) takes
// the account's data out of this cloud. No runtime imports: the tool runs this file in plain Node.

import type { Env } from "./index";

const CLERK = "https://api.clerk.com/v1";
const DAY = 86_400_000;
const IDLE_DAYS = 30;
const PAGE = 100;
/** Deletions in one run; the rest wait for the next. Keeps a wrong run small, and a run under 50 outgoing requests
 * (a Worker's limit on the free plan): two a deletion, and a few to list. */
export const MAX_DELETIONS = 20;

/** Whether the earliest deletion time (`2027-01-18T08:10Z`) has come. Unset, written any other way or not a real time:
 * never. Compared with the time written back, since `Date.parse` reads February 30 as March 2. */
export const deletionAllowed = (from: string | undefined, now: number) => {
  const at = Date.parse(from ?? "");
  return now >= at && new Date(at).toISOString() === from?.replace(/Z$/, ":00.000Z");
};

/** Sandboxes, CI runs and the fixed `cloud-e2e` account: made and deleted by their own tools (apps/desktop/tools). */
const TEST_ACCOUNT = /\+clerk_test@example\.com$/i;

/** When each account last did anything in this cloud, and whether a computer of its is connected right now. Hosts and
 * phones use the cloud with their own keys, which Clerk never sees. `last_seen_at` is only written when a computer
 * connects or disconnects, so `online` counts by itself. Nested: D1 takes at most 5 SELECTs in one UNION. */
const CLOUD_ACTIVITY = `
SELECT user_id, MAX(at) AS at, MAX(online) AS online FROM (
  SELECT * FROM (
    SELECT user_id, created_at AS at, 0 AS online FROM accounts
    UNION ALL SELECT owner_user_id, MAX(updated_at, COALESCE(last_seen_at, 0), COALESCE(claimed_at, 0)), online
      FROM computers WHERE owner_user_id IS NOT NULL
    UNION ALL SELECT owner_user_id, MAX(created_at, COALESCE(last_used_at, 0), COALESCE(app_seen_at, 0), COALESCE(signed_out_at, 0)), 0
      FROM devices
    UNION ALL SELECT owner_user_id, last_seen_at, 0 FROM assistant_clients
  )
  UNION ALL SELECT user_id, updated_at, 0 FROM cloud_machines
  UNION ALL SELECT user_id, updated_at, 0 FROM cloud_credentials
  UNION ALL SELECT actor, created_at, 0 FROM audit_events WHERE actor LIKE 'user_%'
) GROUP BY user_id`;

type Activity = { user_id: string; at: number; online: number };

/** The fields of Clerk's user this reads. */
export interface ClerkAccount {
  id: string;
  email_addresses: { email_address: string }[];
  private_metadata?: { keep?: unknown };
  created_at: number;
  last_sign_in_at: number | null;
  last_active_at: number | null;
}

export type Verdict = "test" | "marked" | "active" | "idle";

/** Why an account stays, or `idle`. `marked`: its private metadata has a `keep` (set in Clerk's dashboard). */
export function verdict(u: ClerkAccount, cloud: Activity | undefined, now: number): Verdict {
  if (u.email_addresses.some((e) => TEST_ACCOUNT.test(e.email_address))) return "test";
  if (u.private_metadata?.keep) return "marked";
  // Clerk's `last_active_at` is up to a day behind.
  const last = Math.max(u.created_at, u.last_sign_in_at ?? 0, (u.last_active_at ?? 0) + DAY, cloud?.at ?? 0);
  // Written so that a missing time (NaN) is never idle.
  return !cloud?.online && now - last >= IDLE_DAYS * DAY ? "idle" : "active";
}

/** User ids only, never an email or a name. `waiting`: idle ones past this run's `MAX_DELETIONS`. */
export interface IdleReport {
  mode: "report" | "delete";
  total: number;
  kept: Record<Exclude<Verdict, "idle">, number>;
  idle: string[];
  deleted: string[];
  cameBack: string[];
  failed: string[];
  waiting: number;
}

/** Lists the idle accounts and, only with `mode: "delete"` and once `IDLE_ACCOUNTS_DELETE_FROM` has come, deletes them
 * (the report's `mode` says which it did). Throws before any deletion when the key isn't for the development instance
 * this cloud signs in with (`CLERK_ISSUER`), or the accounts or their activity can't be read in full. */
export async function idleAccounts(
  env: { DB: Pick<D1Database, "prepare">; CLERK_ISSUER: string; CLERK_SECRET_KEY?: string; IDLE_ACCOUNTS_DELETE_FROM?: string },
  requested: IdleReport["mode"],
  now: number,
): Promise<IdleReport> {
  const mode = requested === "delete" && deletionAllowed(env.IDLE_ACCOUNTS_DELETE_FROM, now) ? "delete" : "report";
  const key = env.CLERK_SECRET_KEY;
  if (!key?.startsWith("sk_test_")) throw new Error("idle accounts: only a Clerk development key (sk_test_…) is accepted");
  const request = (method: string, path: string) =>
    fetch(CLERK + path, { method, headers: { Authorization: `Bearer ${key}` }, signal: AbortSignal.timeout(20_000) });
  const get = async <T>(path: string): Promise<T> => {
    const res = await request("GET", path);
    if (!res.ok) throw new Error(`Clerk GET ${path.split("?")[0]}: ${res.status}`);
    return res.json();
  };
  const activity = async () => {
    const { results } = await env.DB.prepare(CLOUD_ACTIVITY).all<Activity>();
    // This instance always has accounts here: none means another database, not that nobody is active.
    if (!results.length) throw new Error("idle accounts: the cloud database has no accounts");
    return new Map(results.map((r) => [r.user_id, r]));
  };

  const instance = await get<{ environment_type?: string }>("/instance");
  if (instance.environment_type !== "development") throw new Error("idle accounts: not Clerk's development instance");
  // Another instance's users are unknown to this database, so all of them would look idle.
  const domains = await get<{ data: { frontend_api_url: string }[] }>("/domains");
  if (!domains.data.some((d) => d.frontend_api_url === env.CLERK_ISSUER)) throw new Error("idle accounts: the key is not for this cloud's Clerk instance");
  const users: ClerkAccount[] = [];
  let page: ClerkAccount[];
  do {
    page = await get(`/users?limit=${PAGE}&offset=${users.length}&order_by=created_at`);
    users.push(...page);
  } while (page.length === PAGE);
  const cloud = await activity();

  const report: IdleReport = {
    mode, total: users.length, kept: { test: 0, marked: 0, active: 0 }, idle: [], deleted: [], cameBack: [], failed: [], waiting: 0,
  };
  for (const u of users) {
    const v = verdict(u, cloud.get(u.id), now);
    if (v === "idle") report.idle.push(u.id);
    else report.kept[v]++;
  }
  report.waiting = Math.max(0, report.idle.length - MAX_DELETIONS);
  if (mode !== "delete") return report;

  for (const id of report.idle.slice(0, MAX_DELETIONS)) {
    try {
      // Read again right before: its owner may have just come back.
      const fresh = verdict(await get<ClerkAccount>(`/users/${id}`), (await activity()).get(id), now);
      if (fresh !== "idle") {
        report.cameBack.push(id);
        continue;
      }
      const res = await request("DELETE", `/users/${id}`);
      if (!res.ok) throw new Error(`Clerk DELETE: ${res.status}`);
      report.deleted.push(id);
    } catch (e) {
      console.error("idle account not deleted", { id, error: e instanceof Error ? e.message : String(e) });
      report.failed.push(id);
    }
  }
  return report;
}

/** The dev Worker's daily run: it deletes only with `IDLE_ACCOUNTS=delete`, and then not before
 * `IDLE_ACCOUNTS_DELETE_FROM`. Each leaves its report in `audit_events` (30 days), since the Worker keeps no logs. */
export async function idleAccountsCron(env: Env, now: number): Promise<void> {
  const report = await idleAccounts(env, env.IDLE_ACCOUNTS === "delete" ? "delete" : "report", now);
  await env.DB.prepare("INSERT INTO audit_events(actor, action, target, result, created_at) VALUES ('system', 'accounts.idle', NULL, ?, ?)")
    .bind(JSON.stringify(report), now)
    .run();
  if (report.failed.length) throw new Error(`idle accounts: ${report.failed.length} not deleted`);
}
