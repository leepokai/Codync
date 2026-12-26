// *Add to the network* for a cloud computer (docs/features/codync-network.md, "Set it up"): the desktop app's host,
// in the network, makes an invite and seals it to the cloud computer's box key, the way it would hand one to a
// computer it manages over SSH; this cloud only carries the sealed invite to it (`networkInvites` in that computer's
// state) and can't read it. The cloud computer joins and says how it went; the invite is then dropped, so the button
// works again.

import type { Env } from "../index";
import { randomId } from "../auth";
import { machineFor } from "../cloud-machines";
import { ApiError, body, host, notify, str, type Ctx } from "./common";

/** As long as the invite inside works (`codync_network::INVITE_FOR`). */
const INVITE_TTL_MS = 3_600_000;

const NETWORK = /^[A-Za-z0-9_-]{1,128}$/;

/** The sealed invites waiting for `computerId`. */
export async function networkInvitesFor(env: Env, computerId: string, now: number) {
  const { results } = await env.DB.prepare("SELECT id, sealed FROM network_invites WHERE computer_id = ? AND expires_at > ?")
    .bind(computerId, now)
    .all<{ id: string; sealed: string }>();
  return results.map((r) => ({ inviteId: r.id, sealed: r.sealed }));
}

/** `POST /v1/host/network-invites {computerId, network, sealed}` (Sig(host)): an invite into `network` for one of the
 * same account's cloud computers, sealed to its box key. One per computer and network at a time; the cloud computer
 * hears of it at once. It comes from one of the user's own computers, where someone pressed the button: a cloud
 * computer joins networks and invites nobody into one. */
export async function hostSendNetworkInvite(c: Ctx) {
  const comp = await host(c);
  if (!comp.owner_user_id) throw new ApiError("forbidden", "This computer isn't in your Codync account.");
  if (await machineFor(c.env, comp.id)) throw new ApiError("forbidden", "a cloud computer sends no network invites");
  const b = body(c);
  const target = str(b, "computerId", 64);
  const network = str(b, "network", 128);
  const sealed = str(b, "sealed", 16384);
  if (!NETWORK.test(network)) throw new ApiError("badRequest", "Invalid network");
  const cloud = await c.env.DB.prepare(
    "SELECT 1 FROM cloud_machines m JOIN computers c ON c.id = m.computer_id WHERE m.computer_id = ? AND m.user_id = ? AND m.state != 'deleted' AND c.owner_user_id = ?",
  )
    .bind(target, comp.owner_user_id, comp.owner_user_id)
    .first();
  if (!cloud) throw new ApiError("notFound");
  // A row whose invite expired before it was used is replaced.
  await c.env.DB.prepare("DELETE FROM network_invites WHERE computer_id = ? AND network = ? AND expires_at <= ?").bind(target, network, c.now).run();
  const added = await c.env.DB.prepare(
    "INSERT OR IGNORE INTO network_invites(id, user_id, computer_id, network, sealed, expires_at, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
  )
    .bind(randomId("ni_"), comp.owner_user_id, target, network, sealed, c.now + INVITE_TTL_MS, c.now)
    .run();
  if (added.meta.changes) await notify(c.env, target);
  return { sent: added.meta.changes > 0 };
}

/** `POST /v1/host/network-invites/:id {outcome}` (Sig(host)): the cloud computer used its invite (`joined`, `already`:
 * it was in that network, or `failed`). The invite is dropped either way, so another can be sent (after it leaves, say). */
export async function hostNetworkInviteDone(c: Ctx, [id]: string[]) {
  const comp = await host(c);
  const outcome = str(body(c), "outcome", 16);
  if (outcome !== "joined" && outcome !== "already" && outcome !== "failed") throw new ApiError("badRequest", "Invalid outcome");
  const gone = await c.env.DB.prepare("DELETE FROM network_invites WHERE id = ? AND computer_id = ?").bind(id, comp.id).run();
  if (!gone.meta.changes) throw new ApiError("notFound");
  return {};
}
