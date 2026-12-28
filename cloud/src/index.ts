// Codync cloud: accounts (Clerk), computers, access grants (D1) and the end-to-end encrypted relay
// (one ComputerRelay Durable Object per computer). The cloud only ever sees ciphertext and routing
// metadata; the host stays the sole authority on which devices may decrypt (docs/reference/remote-relay.md).

import * as api from "./api";
import { ApiError, type Ctx } from "./api";
import { checkAppFloor, parseApp } from "./app-versions";
import { macDownload, trimDevMac } from "./mac-releases";
import { trimDevHosts } from "./host-retention";
import { idleAccountsCron } from "./idle-accounts";
import type { ComputerRelay } from "./relay";
import { nudgeReleaseGate } from "./release-gate";
import { icon, MAX_ICON_BYTES } from "./routes/icons";
import { readBody } from "./request-body";

export { ComputerRelay } from "./relay";

export interface Env {
  DEV_HOST_RELEASES?: R2Bucket;
  ICONS?: R2Bucket;
  ICON_LIMITER?: RateLimit;
  DB: D1Database;
  RELAY: DurableObjectNamespace<ComputerRelay>;
  /** Workers Rate Limiting binding for new computer registrations. */
  REGISTER_LIMITER?: RateLimit;
  /** Server-only Cloudflare Realtime TURN key and credential-issuing token. */
  TURN_KEY_ID?: string;
  TURN_KEY_API_TOKEN?: string;
  TURN_LIMITER?: RateLimit;
  /** Public routine webhook deliveries per sender IP and hook. */
  HOOK_LIMITER?: RateLimit;
  /** Cloud assistant (MCP connector) requests per account. */
  ASSISTANT_LIMITER?: RateLimit;
  /** Short pairing codes typed per account and per IP. */
  PAIRING_CODE_LIMITER?: RateLimit;
  CLERK_ISSUER: string;
  CLERK_SECRET_KEY?: string;
  /** dev / e2e only: networkless verification with this public key. */
  CLERK_JWT_KEY?: string;
  CLERK_AUTHORIZED_PARTIES?: string;
  CLERK_WEBHOOK_SECRET?: string;
  /** Ed25519 private key (JWK JSON) that signs device certificates; hosts compile in its public half. */
  DEVICE_CERT_KEY?: string;
  /** "1": the relay and public webhooks are only for computers in an account (`relayNeedsAccount`). */
  RELAY_NEEDS_ACCOUNT?: string;
  /** "1": a deleted account's row keeps no email (`forgetsDeletedEmail`). */
  FORGET_DELETED_EMAIL?: string;
  /** GitHub token (Actions: write) that wakes the release gate; unset outside production. */
  RELEASE_GATE_TOKEN?: string;
  /** Codync Cloud, on each user's own provider account: the keys that seal the API keys users give it (`secrets.ts`;
   * unset = no cloud computers), the providers' base URLs (tests), and how often one account may save a key. */
  CLOUD_SECRET_KEYS?: string;
  BOAT_API_URL?: string;
  INSTABOX_API_URL?: string;
  E2B_API_URL?: string;
  BOXD_API_URL?: string;
  CLOUD_KEY_LIMITER?: RateLimit;
  /** Dev and test clouds (docs/guides/cloud-computer-testing.md): `CODYNC_…=value` pairs for a cloud computer's
   * host service (its cloud URL, analytics off, a short idle time); a host build to run instead of the release;
   * the provider name prefix, so test machines are easy to find and sweep. */
  CLOUD_HOST_ENV?: string;
  CLOUD_HOST_BINARY_URL?: string;
  /** The release channel cloud computers install and update from (`host-releases.ts`): unset = GitHub's releases;
   * dev sets the dev channel. */
  HOST_RELEASES_URL?: string;
  CLOUD_MACHINE_PREFIX?: string;
  /** Seconds after which the provider stops a cloud computer on its own; needed on Boat's trial (≤ 7200). */
  CLOUD_AUTO_STOP_SECONDS?: string;
  /** Emergency floors (docs/plans/codync-cloud.md, cloud hard update): cloud hosts below `HOST_FLOOR` update at
   * once and self-hosted ones may not register; apps below their platform's floor get `426`. */
  HOST_FLOOR?: string;
  HOST_FLOOR_REASON?: string;
  APP_FLOOR_IOS?: string;
  APP_FLOOR_ANDROID?: string;
  APP_FLOOR_DESKTOP?: string;
  APP_FLOOR_REASON?: string;
  /** PostHog's ingestion host for Codync Cloud's own events (`analytics.ts`); unset = nothing is sent. `ANALYTICS_ENV`
   * "dev" marks them `env: dev` (main otherwise). */
  POSTHOG_HOST?: string;
  ANALYTICS_ENV?: string;
  /** dev only: "delete" lets the daily run delete idle dev accounts, from `IDLE_ACCOUNTS_DELETE_FROM` (UTC,
   * `2027-01-18T08:10Z`) on; otherwise it only lists them (`idle-accounts.ts`). */
  IDLE_ACCOUNTS?: string;
  IDLE_ACCOUNTS_DELETE_FROM?: string;
}

type Handler = (c: Ctx, params: string[]) => Promise<unknown>;

/** Above every route's own limit (64 KB bodies); the routes check theirs. */
const MAX_REQUEST = 128 * 1024;

/** wrangler.toml's crons, matched exactly: one that matches neither throws. */
const SWEEP_CRON = "*/15 * * * *";
const RELEASE_GATE_CRON = "*/5 * * * *";
/** dev only. */
const HOST_RETENTION_CRON = "15 20 * * *";
const IDLE_ACCOUNTS_CRON = "40 3 * * *";

const ID = "([A-Za-z0-9_-]{1,64})";
const routes: [string, RegExp, Handler][] = [
  ["PUT", /^\/v1\/host\/icons\/([^/]+)$/, icon],
  ["GET", /^\/v1\/host\/icons\/([^/]+)$/, icon],
  ["DELETE", /^\/v1\/host\/icons\/([^/]+)$/, icon],
  ["GET", /^\/v1\/health$/, api.health],
  ["GET", /^\/v1\/oauth\/callback$/, api.oauthCallback],
  ["GET", /^\/v1\/oauth\/callback\/dev$/, api.oauthDevCallback],
  ["GET", /^\/v1\/me$/, api.me],
  ["POST", /^\/v1\/devices$/, api.registerDevice],
  ["GET", /^\/v1\/devices$/, api.listDevices],
  ["POST", /^\/v1\/devices\/certificate$/, api.deviceCertificate],
  ["POST", /^\/v1\/devices\/sign-out$/, api.signOutDevice],
  ["DELETE", new RegExp(`^/v1/devices/${ID}$`), api.revokeDevice],
  ["POST", /^\/v1\/claims$/, api.createClaim],
  ["POST", /^\/v1\/cloud-computers$/, api.createCloudComputer],
  ["GET", /^\/v1\/cloud-computers$/, api.getCloudComputers],
  ["GET", /^\/v1\/cloud-computers\/importable$/, api.importableCloudComputers],
  ["PATCH", new RegExp(`^/v1/cloud-computers/${ID}$`), api.renameCloudComputer],
  ["DELETE", new RegExp(`^/v1/cloud-computers/${ID}$`), api.deleteCloudComputer],
  ["DELETE", new RegExp(`^/v1/cloud-computers/${ID}/snapshots$`), api.deleteCloudSnapshots],
  ["GET", /^\/v1\/keeper\/vault-key$/, api.keeperVaultKey],
  ["PUT", new RegExp(`^/v1/cloud-credentials/${ID}$`), api.saveCloudCredential],
  ["DELETE", new RegExp(`^/v1/cloud-credentials/${ID}$`), api.deleteCloudCredential],
  ["POST", new RegExp(`^/v1/claims/${ID}/complete$`), api.completeClaim],
  ["GET", /^\/v1\/computers$/, api.listComputers],
  ["PATCH", new RegExp(`^/v1/computers/${ID}$`), api.renameComputer],
  ["DELETE", new RegExp(`^/v1/computers/${ID}$`), api.removeComputer],
  ["POST", new RegExp(`^/v1/computers/${ID}/access-requests$`), api.createAccessRequest],
  ["GET", new RegExp(`^/v1/computers/${ID}/grants$`), api.listGrants],
  ["DELETE", new RegExp(`^/v1/computers/${ID}/grants/${ID}$`), api.revokeGrant],
  ["GET", new RegExp(`^/v1/access-requests/${ID}$`), api.getAccessRequest],
  ["POST", new RegExp(`^/v1/access-requests/${ID}/reveal$`), api.revealAccessRequest],
  ["DELETE", new RegExp(`^/v1/access-requests/${ID}$`), api.cancelAccessRequest],
  ["POST", /^\/v1\/host\/register$/, api.hostRegister],
  ["POST", /^\/v1\/host\/claim$/, api.hostClaim],
  ["POST", /^\/v1\/host\/sleep$/, api.hostSleep],
  ["GET", /^\/v1\/host\/sleep$/, api.hostSleepState],
  ["POST", /^\/v1\/host\/analytics$/, api.hostAnalytics],
  ["GET", /^\/v1\/host\/state$/, api.hostState],
  ["POST", /^\/v1\/host\/assistants\/rename$/, api.hostRenameAssistant],
  ["POST", /^\/v1\/host\/assistants\/forget$/, api.hostForgetAssistant],
  ["POST", /^\/v1\/host\/screen-ice$/, api.hostScreenIce],
  ["POST", new RegExp(`^/v1/host/access-requests/${ID}/nonce$`), api.hostNonce],
  ["POST", new RegExp(`^/v1/host/access-requests/${ID}/decision$`), api.hostDecision],
  ["POST", new RegExp(`^/v1/host/grants/${ID}/revoke$`), api.hostRevokeGrant],
  ["POST", /^\/v1\/host\/unclaim$/, api.hostUnclaim],
  ["POST", /^\/v1\/host\/network-keys$/, api.hostNetworkKeys],
  ["POST", /^\/v1\/host\/network-invites$/, api.hostSendNetworkInvite],
  ["POST", new RegExp(`^/v1/host/network-invites/${ID}$`), api.hostNetworkInviteDone],
  ["POST", /^\/v1\/host\/pairing-codes$/, api.createPairingCode],
  ["GET", new RegExp(`^/v1/pairing-codes/${ID}$`), api.redeemPairingCode],
  ["GET", /^\/v1\/relay\/host$/, api.relayHost],
  // Any segment reaches the handler so a malformed computerId gets its 400 (§7.1).
  ["GET", /^\/v1\/relay\/device\/([^/]+)$/, api.relayDevice],
  ["POST", /^\/v1\/webhooks\/clerk$/, api.clerkWebhook],
  ["POST", new RegExp(`^/v1/hooks/${ID}/${ID}$`), api.routineHook],
  // The cloud assistant's MCP connector (mcp.codync.dev, §7.9).
  ["POST", /^\/mcp$/, api.mcp],
  ["GET", /^\/mcp$/, api.mcpStream],
  ["GET", /^\/\.well-known\/oauth-protected-resource(?:\/mcp)?$/, api.resourceMetadata],
  ["GET", /^\/\.well-known\/oauth-authorization-server$/, api.authServerMetadata],
  ["OPTIONS", /^\/(?:mcp|\.well-known\/oauth-[a-z-]+(?:\/mcp)?)$/, api.assistantPreflight],
];

export default {
  async fetch(req: Request, env: Env, exec: ExecutionContext): Promise<Response> {
    const requestId = req.headers.get("cf-ray") ?? crypto.randomUUID();
    try {
      const url = new URL(req.url);
      if (url.pathname === "/download/macos/Codync-Dev.dmg" && ["GET", "HEAD"].includes(req.method)) {
        return await macDownload(env);
      }
      // An app below an emergency floor is told to update before anything else.
      checkAppFloor(env, parseApp(req.headers.get("Codync-App")));
      for (const [method, pattern, handler] of routes) {
        const m = pattern.exec(url.pathname);
        if (!m || req.method !== method) continue;
        // Every route takes small bodies; refuse a big one before reading it.
        const raw = await readBody(req, handler === icon ? MAX_ICON_BYTES : MAX_REQUEST);
        const out = await handler({ req, env, exec, url, raw, now: Date.now() }, m.slice(1));
        return out instanceof Response ? out : Response.json(out);
      }
      // Its own message tells "no route" from a handler's 404 (tools/release-deploy.py checks new routes by it).
      throw new ApiError("notFound", "no such route");
    } catch (e) {
      const err = e instanceof ApiError ? e : new ApiError("internal");
      if (!(e instanceof ApiError)) console.error("unhandled", { requestId, error: e instanceof Error ? e.stack : String(e) });
      return Response.json({ error: { code: err.code, message: err.message }, requestId }, { status: err.status });
    }
  },

  async scheduled(controller: ScheduledController, env: Env): Promise<void> {
    if (controller.cron === RELEASE_GATE_CRON) await nudgeReleaseGate(env);
    else if (controller.cron === SWEEP_CRON) await api.sweep(env, Date.now());
    else if (controller.cron === HOST_RETENTION_CRON) await Promise.all([trimDevHosts(env), trimDevMac(env)]);
    else if (controller.cron === IDLE_ACCOUNTS_CRON) await idleAccountsCron(env, Date.now());
    else throw new Error(`unknown cron ${controller.cron}`);
  },
} satisfies ExportedHandler<Env>;
