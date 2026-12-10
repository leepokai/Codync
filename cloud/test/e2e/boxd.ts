// boxd for cloud computer runs against a local cloud (docs/guides/cloud-computer-testing.md): the key it uses and a
// sweep of the test machines it made. boxd machines reach the local cloud through the same Cloudflare quick tunnel as
// InstaBox's machines (`instabox.ts`).

import { readFileSync } from "node:fs";
import { decode, frames, grpcWebAnswer, messages, num, text } from "../../machines/src/grpc-web.ts";
import { TEST_PREFIX } from "./harness.ts";

const API = `${process.env.BOXD_API_URL ?? "https://boxd.sh:9443"}/boxd.api.v1.BoxdApi`;

/** The key from BOXD_API_KEY or BOXD_API_KEY_FILE, or null when neither is set. */
export function boxdKey(): string | null {
  const file = process.env.BOXD_API_KEY_FILE;
  const key = process.env.BOXD_API_KEY ?? (file ? readFileSync(file, "utf8").trim() : "");
  delete process.env.BOXD_API_KEY;
  return key || null;
}

/** One gRPC-Web call to `rpc` with `key`; throws unless it worked. */
async function call(key: string, rpc: string, message: Parameters<typeof frames>[0]) {
  const res = await fetch(`${API}/${rpc}`, {
    method: "POST",
    headers: { authorization: `Bearer ${key}`, "content-type": "application/grpc-web+proto", "x-grpc-web": "1" },
    body: frames(message),
  });
  const answer = grpcWebAnswer(new Uint8Array(await res.arrayBuffer()), res.headers);
  if (!res.ok || answer.status !== 0) throw new Error(`boxd ${rpc}: ${res.status} ${answer.status} ${answer.message}`);
  return answer;
}

/** Deletes test machines (named `codync-e2e-…`) older than `olderThanMs`, whatever their state; the org's other
 * machines are never touched. */
export async function sweepBoxd(key: string, olderThanMs: number): Promise<string[]> {
  const listed = await call(key, "ListVms", {});
  const machines = listed.messages[0] ? messages(decode(listed.messages[0]), 1) : [];
  const stale = machines
    .map((m) => ({ id: text(m, 1), name: text(m, 2), createdAt: num(m, 17) * 1000 }))
    .filter((m) => m.name.startsWith(`${TEST_PREFIX}-`) && Date.now() - m.createdAt > olderThanMs);
  for (const m of stale) await call(key, "DestroyVm", { 1: m.id });
  return stale.map((m) => m.id);
}
