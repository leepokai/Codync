// E2B for cloud computer runs against a local cloud (docs/guides/cloud-computer-testing.md): the key it uses and a sweep
// of the test sandboxes it made. E2B sandboxes reach the local cloud through the same Cloudflare quick tunnel as
// InstaBox's machines (`instabox.ts`).

import { readFileSync } from "node:fs";
import { TEST_PREFIX } from "./harness.ts";

const API = process.env.E2B_API_URL ?? "https://api.e2b.app";

/** The key from E2B_API_KEY or E2B_API_KEY_FILE, or null when neither is set. */
export function e2bKey(): string | null {
  const file = process.env.E2B_API_KEY_FILE;
  const key = process.env.E2B_API_KEY ?? (file ? readFileSync(file, "utf8").trim() : "");
  delete process.env.E2B_API_KEY;
  return key || null;
}

/** Deletes test sandboxes (Codync's name `codync-e2e-…` in their metadata) older than `olderThanMs`, running or paused;
 * the account's other sandboxes are never touched. */
export async function sweepE2b(key: string, olderThanMs: number): Promise<string[]> {
  const headers = { "X-API-Key": key };
  const res = await fetch(`${API}/v2/sandboxes?state=running,paused&limit=100`, { headers });
  if (!res.ok) throw new Error(`E2B list: ${res.status}`);
  const list = (await res.json()) as { sandboxID: string; startedAt: string; metadata?: { name?: string } | null }[];
  const stale = list.filter((s) => s.metadata?.name?.startsWith(`${TEST_PREFIX}-`) && Date.now() - Date.parse(s.startedAt) > olderThanMs);
  for (const s of stale) await fetch(`${API}/sandboxes/${encodeURIComponent(s.sandboxID)}`, { method: "DELETE", headers });
  return stale.map((s) => s.sandboxID);
}
