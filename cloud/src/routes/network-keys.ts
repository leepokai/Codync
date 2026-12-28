// Which computers of a codync-network are the user's own: a host says which keys it has in its networks, and its state
// lists those of the account's other computers. A network may hold somebody else's computer, whose key is on no such
// list, so a host lets only its own account's computers share a group (docs/plans/remote-computers-and-groups/groups.md).

import type { Env } from "../index";
import { ApiError, body, host, notifyAccount, type ComputerRow, type Ctx } from "./common";

/** A public key as codync-network writes it: 32 bytes in hex. */
const KEY = /^[0-9a-f]{64}$/;
const MAX_KEYS = 32;

/** `networkKeys` in a host's state: `mine`, those it last sent, and `account`, those of its account's other computers
 * (none unless the account is `active`). */
export async function networkKeysFor(env: Env, comp: ComputerRow, active: boolean) {
  const mine = JSON.parse(comp.network_keys) as string[];
  if (!active) return { mine, account: [] };
  const { results } = await env.DB.prepare(
    "SELECT network_keys FROM computers WHERE owner_user_id = ? AND id != ? AND status = 'active' ORDER BY id",
  )
    .bind(comp.owner_user_id, comp.id)
    .all<{ network_keys: string }>();
  return { mine, account: results.flatMap((r) => JSON.parse(r.network_keys) as string[]) };
}

/** `POST /v1/host/network-keys {keys}` (Sig(host)): the calling computer's keys, all of them at once. The account's
 * other computers hear of a change at once. */
export async function hostNetworkKeys(c: Ctx) {
  const comp = await host(c);
  const { keys } = body(c);
  if (!Array.isArray(keys) || keys.length > MAX_KEYS || !keys.every((k) => typeof k === "string" && KEY.test(k))) {
    throw new ApiError("badRequest", "Invalid keys");
  }
  const text = JSON.stringify([...new Set(keys as string[])].sort());
  if (text === comp.network_keys) return {};
  await c.env.DB.prepare("UPDATE computers SET network_keys = ?, updated_at = ? WHERE id = ?").bind(text, c.now, comp.id).run();
  await notifyAccount(c.env, comp.owner_user_id, comp.id);
  return {};
}
