// boxd (https://boxd.sh/?ref=Codync, API at https://boxd.sh:9443): KVM machines (Ubuntu 24.04, systemd, a `boxd` user
// with passwordless sudo, home `/home/boxd`, 100 GB disk) billed per second while running. A hibernate writes memory to
// disk and stops billing for compute; a wake resumes it with its processes in about a second, and the disk stays until
// the machine is deleted. A machine idle for 4 hours hibernates on its own. The API is gRPC, which it also serves as
// gRPC-Web over plain HTTP with the API key as the bearer token: each request here is one call, framed
// (`grpc-web.ts`). Nothing can be put on a machine at create: Codync writes its files and starts its setup with `Exec`
// once it runs, the setup as a systemd unit of its own. Machines are made isolated (outside the org's network, with no
// boxd credentials inside). Keys reach every machine of their org.

import { decode, frames, type GrpcAnswer, messages, NO_STATUS, num, type ProtoFields, type ProtoMessage, text } from "./grpc-web";
import { setupCommand } from "./setup-command";
import { type Driver, type Failure, type HttpRequest, type HttpResponse, type ListedMachine, type MachineState, type Outcome, type Setup, exited, OWNER_FAILURES } from "./types";

/** `suspended` is standby: memory kept, woken by the first packet, so as usable as running. */
const STATES: Record<string, MachineState> = {
  pending: "starting",
  starting: "starting",
  migrating: "starting",
  running: "running",
  suspended: "running",
  hibernated: "stopped",
  stopped: "stopped",
  failed: "failed",
  destroyed: "deleted",
};

/** gRPC's status codes, in Codync's words; `RESOURCE_EXHAUSTED` is the org's machine limit unless it says rate. */
const BY_GRPC: Partial<Record<number, Failure>> = {
  3: "refused",
  4: "unavailable",
  5: "notFound",
  6: "refused",
  7: "keyMissingAction",
  8: "machineLimit",
  9: "busy",
  10: "busy",
  13: "unavailable",
  14: "unavailable",
  16: "keyRejected",
};

const BY_STATUS: Partial<Record<number, Failure>> = { 401: "keyRejected", 403: "keyMissingAction", 404: "notFound", 429: "busy" };

/** Sizes as boxd names them: its default (2 vCPU, 8 GiB) and the next one up. */
const SIZES = { small: { 1: 2, 2: 8 * 2 ** 30 }, medium: { 1: 4, 2: 16 * 2 ** 30 } } as const;

/** How much of an exec's stdin goes in one message. */
const STDIN_CHUNK = 1 << 20;

/** `bytes` as stdin messages, in order. */
const stdin = (bytes: Uint8Array): ProtoMessage[] =>
  Array.from({ length: Math.ceil(bytes.length / STDIN_CHUNK) }, (_, i) => ({ 1: bytes.subarray(i * STDIN_CHUNK, (i + 1) * STDIN_CHUNK), 2: true }));

/** Where the setup script goes, beside the files. */
const SETUP_SCRIPT = ".codync-boxd-setup.sh";

/** The setup with its script run by systemd, as a transient unit of the `boxd` user (its output in the same
 * `~/.codync-setup.log`): it runs like any service on the machine, where the agents' user's runtime folder and user
 * manager, which the setup starts, are in reach. */
function asUnit(setup: Setup): Setup {
  const log = '"$HOME/.codync-setup.log"';
  return {
    files: [...setup.files, { path: SETUP_SCRIPT, content: setup.setupScript }],
    setupScript: [
      `exec sudo -n systemd-run --quiet --collect --unit="codync-setup-$(date +%s)" --uid="$(id -u)" --gid="$(id -g)"`,
      `--working-directory="$HOME" -p StandardOutput=append:${log} -p StandardError=append:${log} /bin/bash "$HOME/${SETUP_SCRIPT}"`,
    ].join(" "),
  };
}

/** One gRPC-Web call to `rpc` with these messages (a stream's, in order). */
const call = (rpc: string, ...body: ProtoMessage[]): HttpRequest => ({
  method: "POST",
  path: `/boxd.api.v1.BoxdApi/${rpc}`,
  headers: { "content-type": "application/grpc-web+proto", "x-grpc-web": "1" },
  raw: frames(...body),
});

/** A call that only reads. */
const read = (rpc: string, message: ProtoMessage): HttpRequest => ({ ...call(rpc, message), read: true });

/** The answer's gRPC part, when it has one (a proxy in front answers plain HTTP). */
const grpc = (res: HttpResponse) => {
  const b = res.body as Partial<GrpcAnswer> | null;
  return b && Array.isArray(b.messages) && typeof b.status === "number" ? (b as GrpcAnswer) : null;
};

const ok = (res: HttpResponse) => res.status >= 200 && res.status < 300 && grpc(res)?.status === 0;

const badResponse = (): Outcome<never> => ({
  ok: false,
  code: "badResponse",
  detail: "badResponse",
  message: "boxd answered without a machine",
  retryable: true,
  needsOwner: false,
});

function codeFor(status: number, grpcStatus: number | undefined, message: string): Failure {
  // An answer cut off before its status: the call may not have gone through.
  if (grpcStatus === NO_STATUS) return "unavailable";
  if (grpcStatus === 16 && /expired/i.test(message)) return "keyExpired";
  if (grpcStatus === 8 && /rate/i.test(message)) return "busy";
  // A name already taken is no state to wait out: a create with it never works.
  if (grpcStatus === 9 && /already (taken|exists)/i.test(message)) return "refused";
  const code = grpcStatus === undefined ? undefined : BY_GRPC[grpcStatus];
  return code ?? BY_STATUS[status] ?? (status >= 500 ? "unavailable" : "refused");
}

function failure(res: HttpResponse): Outcome<never> {
  const g = grpc(res);
  if (!g && res.status >= 200 && res.status < 300) return badResponse();
  const failed = g && res.status >= 200 && res.status < 300 ? g.status : undefined;
  const code = codeFor(res.status, failed, g?.message ?? "");
  return {
    ok: false,
    code,
    detail: failed === undefined ? `http${res.status}` : `grpc${failed}`,
    message: g?.message || `boxd answered ${res.status}`,
    retryable: code === "busy" || code === "unavailable",
    needsOwner: OWNER_FAILURES.has(code),
  };
}

/** The answer's first message, read; null when it has none or it isn't protobuf. */
function first(res: HttpResponse): ProtoFields | null {
  const m = grpc(res)?.messages[0];
  if (!m) return null;
  try {
    return decode(m);
  } catch {
    return null;
  }
}

/** A machine as `GetVm` and `ListVms` name it: its id (1), name (2) and status (5). */
const listed = (m: ProtoFields) => ({ id: text(m, 1), name: text(m, 2), state: STATES[text(m, 5)] });

export const boxd: Driver = {
  id: "boxd",
  url: "https://boxd.sh:9443",
  /** `bxd_` and 43 letters and digits. */
  keyPattern: /^bxd_[A-Za-z0-9]{43}$/,

  /** Isolated, with Codync's label; boxd takes no idempotency key, and a second create with the same name is refused,
   * so a create sent twice makes one machine. */
  create: (spec) => call("CreateVm", { 1: spec.name.toLowerCase(), 8: SIZES[spec.size], 12: true, 14: new Map([["codync", "cloud"]]) }),
  get: (id) => read("GetVm", { 1: id }),
  /** A hibernate: memory and processes kept on disk, so the host carries on where it was. */
  sleep: (id) => call("HibernateVm", { 1: id }),
  wake: (id) => call("WakeVm", { 1: id }),
  destroy: (id) => call("DestroyVm", { 1: id }),
  /** One `bash -s` as the `boxd` user with the script on stdin, in messages of 1 MiB (one message holds at most 4 MiB);
   * the end of the request closes stdin. It writes the files and the setup script, and starts the script as a systemd
   * unit of its own (`asUnit`). */
  setup: (m, setup) => call("Exec", { 4: "bash -s", 5: m.id }, ...stdin(new TextEncoder().encode(setupCommand(asUnit(setup))))),
  /** The org's machines. */
  list: {
    request: () => read("ListVms", {}),
    read(res) {
      if (!ok(res)) return failure(res);
      const answer = first(res);
      if (!answer) return badResponse();
      const machines: ListedMachine[] = [];
      for (const m of messages(answer, 1).map(listed)) {
        if (m.id && m.state && m.state !== "deleted") machines.push({ id: m.id, name: m.name || m.id, state: m.state });
      }
      return { ok: true, value: machines };
    },
  },
  /** Any working key may read who it belongs to. */
  checkKey: () => read("Whoami", {}),
  /** A key belongs to one org and can't make keys or change billing. */
  checkAdmin: () => null,

  /** A machine (`GetVm`), a create's answer (the machine in its field 9), or the empty answer of a hibernate or a wake:
   * read as starting, since only a wake's answer is read for its state (a sleep's only for whether it worked). */
  machine(res) {
    if (!ok(res)) return failure(res);
    const raw = grpc(res)!.messages[0];
    if (raw?.length === 0) return { ok: true, value: { provider: "boxd", id: "", state: "starting" } };
    const answer = first(res);
    if (!answer) return badResponse();
    const nested = answer.get(9)?.[0];
    const m = nested instanceof Uint8Array ? listed(decode(nested)) : listed(answer);
    // A create's answer without the machine has its status in field 6.
    const state = m.state ?? (nested ? undefined : STATES[text(answer, 6)]);
    if (!m.id || !state) return badResponse();
    return { ok: true, value: { provider: "boxd", id: m.id, state } };
  },
  /** An exec counts only when its command exited 0: the last message carries the exit code (field 6). */
  done(res) {
    if (!ok(res)) return failure(res);
    const last = grpc(res)!.messages.at(-1);
    if (!last) return { ok: true, value: null };
    let exit: number;
    try {
      exit = num(decode(last), 6);
    } catch {
      return { ok: true, value: null };
    }
    return exit === 0 ? { ok: true, value: null } : exited(exit);
  },
  deleted: (res) => (ok(res) || grpc(res)?.status === 5 ? { ok: true, value: null } : failure(res)),
  isAdmin: () => null,
};
