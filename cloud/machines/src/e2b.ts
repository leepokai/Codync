// E2B (https://e2b.dev, API at https://api.e2b.app): Firecracker sandboxes (Debian 12, systemd, a `user` with
// passwordless sudo, home `/home/user`) billed per second while running. A pause keeps memory and processes, takes and
// resumes in under a second, and is kept until the sandbox is deleted. A sandbox stops itself at its timeout, which
// `autoPause` turns into a pause; one run lasts at most 1 h on the free plan (24 h on Pro), so the cron renews it while
// it runs (`keepAwake`) and a phone's message wakes it again. Nothing can be put on a sandbox at create: Codync runs
// its setup through the sandbox's own envd once it runs (a Connect call that takes the sandbox's envd token, not the
// key). The default template has 2 vCPU and 512 MiB, which only a team with resizable templates may change; the setup
// adds swap. Keys reach every sandbox of their project.

import { envelope } from "./connect";
import { setupCommand } from "./setup-command";
import { type Driver, type Failure, type HttpResponse, type ListedMachine, type MachineState, type Outcome, exited, OWNER_FAILURES } from "./types";

const STATES: Record<string, MachineState> = {
  running: "running",
  resuming: "starting",
  pausing: "stopping",
  paused: "stopped",
  killed: "deleted",
};

const BY_STATUS: Partial<Record<number, Failure>> = { 401: "keyRejected", 402: "planRequired", 403: "planRequired", 404: "notFound", 409: "busy", 429: "busy" };

/** Every plan's longest run (Hobby's hour): a longer one is refused there. Renewed while it runs (`keepAwake`). */
const TIMEOUT_SECONDS = 3600;

const sandboxPath = (id: string) => `/sandboxes/${encodeURIComponent(id)}`;

function failure(res: HttpResponse): Outcome<never> {
  const b = res.body as { message?: unknown; error_code?: unknown } | null;
  const message = typeof b?.message === "string" ? b.message : `E2B answered ${res.status}`;
  const code = BY_STATUS[res.status] ?? (res.status >= 500 ? "unavailable" : "refused");
  return {
    ok: false,
    code,
    detail: typeof b?.error_code === "string" ? b.error_code : `http${res.status}`,
    message,
    retryable: code === "busy" || code === "unavailable",
    needsOwner: OWNER_FAILURES.has(code),
  };
}

const ok = (res: HttpResponse) => res.status >= 200 && res.status < 300;

const badResponse = (): Outcome<never> => ({
  ok: false,
  code: "badResponse",
  detail: "badResponse",
  message: "E2B answered without a sandbox",
  retryable: true,
  needsOwner: false,
});

/** A sandbox's state as a list or `get` names it; one just made or connected to runs. */
const stateOf = (raw: unknown): MachineState | undefined => (raw === undefined ? "running" : typeof raw === "string" ? STATES[raw] : undefined);

export const e2b: Driver = {
  id: "e2b",
  url: "https://api.e2b.app",
  /** `e2b_` and 40 hex digits. */
  keyPattern: /^e2b_[0-9a-f]{40}$/,
  keyHeader: "X-API-Key",

  /** E2B names no sandbox: Codync's name goes in its metadata, where the list reads it back. */
  create: (spec, idempotencyKey) => ({
    method: "POST",
    path: "/v2/sandboxes",
    // E2B takes only `[a-z0-9-]` there (checked 2026-12-07: a claim id is refused with 400).
    headers: { "Idempotency-Key": idempotencyKey.toLowerCase().replace(/[^a-z0-9-]/g, "-") },
    body: { templateID: "base", timeout: TIMEOUT_SECONDS, autoPause: true, metadata: { codync: "cloud", name: spec.name.toLowerCase() } },
  }),
  get: (id) => ({ method: "GET", path: sandboxPath(id) }),
  /** A pause: memory and processes kept. */
  sleep: (id) => ({ method: "POST", path: `${sandboxPath(id)}/pause` }),
  /** Resumes a paused sandbox (a running one just answers). */
  wake: (id) => ({ method: "POST", path: `/v2${sandboxPath(id)}/connect`, body: { timeout: TIMEOUT_SECONDS } }),
  destroy: (id) => ({ method: "DELETE", path: sandboxPath(id) }),
  keepAwake: (id) => ({ method: "POST", path: `${sandboxPath(id)}/timeout`, body: { timeout: TIMEOUT_SECONDS } }),
  /** One `bash -c` as `user` through envd's process service, with the sandbox's own token. */
  setup: (m, setup) => ({
    method: "POST",
    path: "",
    url: `https://49983-${encodeURIComponent(m.id)}.e2b.app/process.Process/Start`,
    headers: {
      "content-type": "application/connect+json",
      "connect-protocol-version": "1",
      "x-access-token": m.access ?? "",
      authorization: `Basic ${btoa("user:")}`,
    },
    raw: envelope({ process: { cmd: "/bin/bash", args: ["-c", setupCommand(setup)] } }),
  }),
  list: {
    request: () => ({ method: "GET", path: "/v2/sandboxes?state=running,paused&limit=100" }),
    read(res) {
      if (!ok(res)) return failure(res);
      if (!Array.isArray(res.body)) return badResponse();
      const machines: ListedMachine[] = [];
      for (const s of res.body as { sandboxID?: unknown; state?: unknown; metadata?: { name?: unknown } | null }[]) {
        const state = stateOf(s.state);
        if (typeof s.sandboxID !== "string" || !state || state === "deleted") continue;
        machines.push({ id: s.sandboxID, name: typeof s.metadata?.name === "string" ? s.metadata.name : s.sandboxID, state });
      }
      return { ok: true, value: machines };
    },
  },
  checkKey: () => ({ method: "GET", path: "/v2/sandboxes?limit=1" }),
  /** A key belongs to one project and can't run the account. */
  checkAdmin: () => null,

  /** A sandbox (`create`, `get`, `connect`), or a pause's empty answer; a pause of one already paused is done too. */
  machine(res) {
    if (res.status === 204) return { ok: true, value: { provider: "e2b", id: "", state: "stopping" } };
    const b = res.body as { sandboxID?: unknown; state?: unknown; envdAccessToken?: unknown; message?: unknown } | null;
    if (res.status === 409 && typeof b?.message === "string" && b.message.includes("already paused")) {
      return { ok: true, value: { provider: "e2b", id: "", state: "stopped" } };
    }
    if (!ok(res)) return failure(res);
    const state = stateOf(b?.state);
    if (typeof b?.sandboxID !== "string" || !state) return badResponse();
    return {
      ok: true,
      value: { provider: "e2b", id: b.sandboxID, state, ...(typeof b.envdAccessToken === "string" ? { access: b.envdAccessToken } : {}) },
    };
  },
  /** A Connect stream counts only when it ended without an error and its command exited 0. */
  done(res) {
    if (!ok(res)) return failure(res);
    if (!Array.isArray(res.body)) return { ok: true, value: null };
    for (const m of res.body as { error?: { code?: unknown; message?: unknown }; event?: { end?: { exitCode?: unknown } } }[]) {
      if (m.error) {
        const detail = typeof m.error.code === "string" ? m.error.code : "error";
        return { ok: false, code: "refused", detail, message: String(m.error.message ?? detail), retryable: true, needsOwner: false };
      }
      const exit = m.event?.end?.exitCode;
      if (exit !== undefined && exit !== 0) return exited(exit);
    }
    return { ok: true, value: null };
  },
  deleted: (res) => (ok(res) || res.status === 404 ? { ok: true, value: null } : failure(res)),
  isAdmin: () => null,
};
