// The account's cloud assistant apps (docs/plans/cloud-assistant-addresses.md §1): one address per OAuth client,
// never per conversation. Clerk names a client by its Client ID Metadata Document's URL, which it fetched from that
// URL's domain, so the name comes from the domain and never from what the client calls itself.

import type { Env } from "./index";
import { notify } from "./routes/common";

export interface AssistantRow {
  client_id: string;
  address: string;
  label: string;
  domain: string | null;
  created_at: number;
  last_seen_at: number;
}

/** What hosts and assistants see of one. */
export const assistantView = (r: AssistantRow) => ({
  clientId: r.client_id,
  address: r.address,
  label: r.label,
  domain: r.domain,
  lastSeenAt: r.last_seen_at,
  // What analytics may name it by: a known app, or `other`.
  family: (r.domain && knownApp(r.domain)?.[1]) || "other",
});

/** An address name's longest, as the host's (`network::handles::MAX_LEN`). */
const MAX_LEN = 40;
/** `last_seen_at` is written at most this often. */
const SEEN_EVERY_MS = 10 * 60_000;

/** Domains of the known assistant apps, with their names. */
const KNOWN: [string[], string, string][] = [
  [["chatgpt.com", "openai.com"], "chatgpt", "ChatGPT"],
  [["claude.ai", "anthropic.com"], "claude", "Claude"],
  [["grok.com", "x.ai"], "grok", "Grok"],
];

/** A name as an address holds it, as the host's `network::handle`: lowercase letters and digits (any script), `_`, and
 * dashes for everything else; `fallback` when nothing is left. */
export function handle(name: string, fallback = "assistant"): string {
  let out = "";
  for (const ch of name.trim().toLowerCase()) {
    if (/[\p{L}\p{N}_]/u.test(ch)) out += ch;
    else if (out && !out.endsWith("-")) out += "-";
  }
  out = [...out.replace(/-+$/, "")].slice(0, MAX_LEN).join("");
  return out || fallback;
}

/** The domain a client id was fetched from, `null` for a client registered in Clerk itself. */
export function domainOf(clientId: string): string | null {
  try {
    const u = new URL(clientId);
    return u.protocol === "https:" ? u.hostname.toLowerCase().replace(/^www\./, "") : null;
  } catch {
    return null;
  }
}

/** The address name and label a new client gets from its domain. */
export function nameFor(domain: string | null): { base: string; label: string } {
  if (!domain) return { base: "assistant", label: "Cloud assistant" };
  const known = knownApp(domain);
  if (known) return { base: known[1], label: known[2] };
  return { base: handle(domain.split(".")[0] ?? ""), label: domain };
}

const knownApp = (domain: string) => KNOWN.find(([ds]) => ds.some((d) => domain === d || domain.endsWith(`.${d}`)));

const row = (env: Env, user: string, clientId: string) =>
  env.DB.prepare("SELECT client_id, address, label, domain, created_at, last_seen_at FROM assistant_clients WHERE owner_user_id = ? AND client_id = ?")
    .bind(user, clientId)
    .first<AssistantRow>();

/** Every address of the account's that is taken: in use or retired. */
async function taken(env: Env, user: string): Promise<Set<string>> {
  const { results } = await env.DB.prepare(
    "SELECT address FROM assistant_clients WHERE owner_user_id = ?1 UNION SELECT address FROM assistant_retired WHERE owner_user_id = ?1",
  )
    .bind(user)
    .all<{ address: string }>();
  return new Set(results.map((r) => r.address));
}

/** `base`, or the first of `base-2`, `base-3`… not in `used`. */
function numbered(base: string, used: Set<string>): string {
  if (!used.has(base)) return base;
  for (let n = 2; ; n++) if (!used.has(`${base}-${n}`)) return `${base}-${n}`;
}

/** The account's computers, told `cloud.changed` so they pull the new list. */
async function tellComputers(env: Env, user: string): Promise<void> {
  const { results } = await env.DB.prepare("SELECT id FROM computers WHERE owner_user_id = ? AND status = 'active'")
    .bind(user)
    .all<{ id: string }>();
  await Promise.all(results.map((r) => notify(env, r.id)));
}

/** `clientId`'s row for `user`, made on its first call (and the computers told). */
export async function register(env: Env, user: string, clientId: string, now: number): Promise<AssistantRow> {
  const known = await row(env, user, clientId);
  if (known) {
    if (now - known.last_seen_at >= SEEN_EVERY_MS) {
      await env.DB.prepare("UPDATE assistant_clients SET last_seen_at = ? WHERE owner_user_id = ? AND client_id = ?")
        .bind(now, user, clientId)
        .run();
      known.last_seen_at = now;
    }
    return known;
  }
  const domain = domainOf(clientId);
  const { base, label } = nameFor(domain);
  // Only a known app's own domain may take its bare name: chatgpt.example.dev is `chatgpt-2`, never `chatgpt`.
  const reserved = domain && knownApp(domain) ? [] : KNOWN.map(([, name]) => name);
  // Two first calls at once may pick the same number: the loser picks again.
  for (let attempt = 0; attempt < 3; attempt++) {
    const address = numbered(base, new Set([...(await taken(env, user)), ...reserved]));
    // Never for a deleted account, even when its deletion lands between the caller's check and this write.
    await env.DB.prepare(
      `INSERT INTO assistant_clients(owner_user_id, client_id, address, label, domain, created_at, last_seen_at)
       SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?6
       WHERE NOT EXISTS (SELECT 1 FROM accounts WHERE user_id = ?1 AND status = 'deleted')
         AND NOT EXISTS (SELECT 1 FROM assistant_retired WHERE owner_user_id = ?1 AND address = ?3)
       ON CONFLICT DO NOTHING`,
    )
      .bind(user, clientId, address, label, domain, now)
      .run();
    const made = await row(env, user, clientId);
    if (made) {
      if (made.address === address && made.created_at === now) await tellComputers(env, user);
      return made;
    }
  }
  throw new Error("couldn't name a new assistant");
}

export async function list(env: Env, user: string): Promise<AssistantRow[]> {
  const { results } = await env.DB.prepare(
    "SELECT client_id, address, label, domain, created_at, last_seen_at FROM assistant_clients WHERE owner_user_id = ? ORDER BY created_at",
  )
    .bind(user)
    .all<AssistantRow>();
  return results;
}

/** Gives `clientId` the address `name` makes; its old one is retired. A name isn't access: no permission changes. */
export async function rename(
  env: Env,
  user: string,
  clientId: string,
  name: string,
): Promise<{ ok: true; assistant: AssistantRow } | { ok: false; error: string }> {
  const current = await row(env, user, clientId);
  if (!current) return { ok: false, error: "No such assistant in this account." };
  const address = handle(name, "");
  if (!address) return { ok: false, error: "Give it a name with letters or digits." };
  if (address === current.address) return { ok: true, assistant: current };
  if ((await taken(env, user)).has(address)) return { ok: false, error: `${address} is taken: an assistant has it, or had it.` };
  // The retired check sits inside the write too: between the read above and this batch, another rename may have
  // taken the name and then given it up. Neither statement runs when the new address is retired by then.
  const unretired = "NOT EXISTS (SELECT 1 FROM assistant_retired WHERE owner_user_id = ?1 AND address = ?3)";
  try {
    const [, moved] = await env.DB.batch([
      env.DB.prepare(
        `INSERT OR IGNORE INTO assistant_retired(owner_user_id, address)
         SELECT owner_user_id, address FROM assistant_clients WHERE owner_user_id = ?1 AND client_id = ?2 AND ${unretired}`,
      ).bind(user, clientId, address),
      env.DB.prepare(`UPDATE assistant_clients SET address = ?3 WHERE owner_user_id = ?1 AND client_id = ?2 AND ${unretired}`).bind(
        user,
        clientId,
        address,
      ),
    ]);
    if (!moved?.meta.changes) return { ok: false, error: `${address} is taken: an assistant has it, or had it.` };
  } catch {
    // Another rename took the name first (the address is unique per account).
    return { ok: false, error: `${address} is taken: an assistant has it, or had it.` };
  }
  await tellComputers(env, user);
  return { ok: true, assistant: { ...current, address } };
}

/** Forgets `clientId`: its address stays retired. Its next call registers it again, under a new address. */
export async function forget(env: Env, user: string, clientId: string): Promise<void> {
  const current = await row(env, user, clientId);
  if (!current) return;
  await env.DB.batch([retireCurrent(env, user, clientId), env.DB.prepare("DELETE FROM assistant_clients WHERE owner_user_id = ? AND client_id = ?").bind(user, clientId)]);
  await tellComputers(env, user);
}

/** Retires the address `clientId` has when the batch runs, not one read before it, so a rename racing another still
 * retires every address it gave up. */
const retireCurrent = (env: Env, user: string, clientId: string) =>
  env.DB.prepare(
    "INSERT OR IGNORE INTO assistant_retired(owner_user_id, address) SELECT owner_user_id, address FROM assistant_clients WHERE owner_user_id = ? AND client_id = ?",
  ).bind(user, clientId);

/** Whether `user`'s account was deleted (its tombstone in `accounts`). */
export async function accountDeleted(env: Env, user: string): Promise<boolean> {
  const r = await env.DB.prepare("SELECT status FROM accounts WHERE user_id = ?").bind(user).first<{ status: string }>();
  return r?.status === "deleted";
}
