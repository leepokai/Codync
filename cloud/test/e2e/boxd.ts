// boxd for cloud computer runs against a local cloud (docs/guides/cloud-computer-testing.md): the key it uses and a sweep
// of the test machines it made. boxd's machines reach the local cloud through the same Cloudflare quick tunnel as
// InstaBox's (`instabox.ts`).

import { readFileSync } from "node:fs";
import { type Fields, frames, grpcWebAnswer, inner, message, readMessage, text } from "../../machines/src/grpc-web.ts";
import { TEST_PREFIX } from "./harness.ts";

const API = process.env.BOXD_API_URL ?? "https://boxd.sh:9443";

/** The key from BOXD_API_KEY or BOXD_API_KEY_FILE, or null when neither is set. */
export function boxdKey(): string | null {
  const file = process.env.BOXD_API_KEY_FILE;
  const key = process.env.BOXD_API_KEY ?? (file ? readFileSync(file, "utf8").trim() : "");
  delete process.env.BOXD_API_KEY;
  return key || null;
}

/** One call; its first message, or a throw with what boxd said. */
async function rpc(key: string, name: string, body = message()): Promise<Fields> {
  const res = await fetch(`${API}/boxd.api.v1.BoxdApi/${name}`, {
    method: "POST",
    headers: { authorization: `Bearer ${key}`, "content-type": "application/grpc-web+proto" },
    body: frames(body),
  });
  const answer = grpcWebAnswer(new Uint8Array(await res.arrayBuffer()), res.headers);
  const read = answer.messages[0] && readMessage(answer.messages[0]);
  if (answer.status !== 0 || !read) throw new Error(`boxd ${name}: HTTP ${res.status}, status ${answer.status} ${answer.message}`);
  return read;
}

/** Deletes test machines (named `codync-e2e-…`) older than `olderThanMs`, awake or hibernated; the organization's other
 * machines are never touched. */
export async function sweepBoxd(key: string, olderThanMs: number): Promise<string[]> {
  const stale: string[] = [];
  for (const listed of inner(await rpc(key, "ListVms"), 1)) {
    if (!text(listed, 2).startsWith(`${TEST_PREFIX}-`)) continue;
    const id = text(listed, 1);
    // `GetVm` says when it was made (field 17, in seconds).
    const [madeAt] = (await rpc(key, "GetVm", message([1, id]))).get(17) ?? [];
    if (olderThanMs === 0 || (typeof madeAt === "number" && Date.now() - madeAt * 1000 > olderThanMs)) stale.push(id);
  }
  for (const id of stale) await rpc(key, "DestroyVm", message([1, id]));
  return stale;
}
