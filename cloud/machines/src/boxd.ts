// boxd (https://boxd.sh, API at https://boxd.sh:9443, its Frankfurt region): KVM machines (Ubuntu 24.04, systemd, a
// `boxd` user with passwordless sudo, home `/home/boxd`) billed per second for what they use while running. A hibernate
// writes memory and processes to disk and a wake brings them back in under a second; the disk stays until the machine is
// deleted. The API is gRPC, which it also answers as gRPC-Web (`grpc-web.ts`), so every request here is a POST with one
// call in it. Nothing can be put on a machine at create: Codync writes its files and starts its setup with `Exec` once it
// runs. Every machine gets a public address, `<name>.boxd.sh`, which passes requests on to whatever listens on a common
// web port, and its certificate puts that name in public logs: Codync's machines ask for a boxd sign-in there, so a dev
// server a bot starts isn't open to anyone and a crawler can't wake a sleeping machine. Keys reach every machine of their
// organization.

import { type Field, type Fields, frames, type GrpcAnswer, inner, message, readMessage, text } from "./grpc-web";
import { setupCommand } from "./setup-command";
import { type Driver, exited, type Failure, type HttpRequest, type HttpResponse, type ListedMachine, type Machine, type MachineState, type Outcome, OWNER_FAILURES, type Size } from "./types";

/** `suspended` is boxd's standby: memory stays in place and the first packet wakes it, so it is as usable as running. */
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

/** gRPC's status codes, in Codync's words. */
const BY_GRPC: Partial<Record<number, Failure>> = {
  4: "unavailable",
  5: "notFound",
  7: "keyMissingAction",
  8: "machineLimit",
  9: "busy",
  10: "busy",
  13: "unavailable",
  14: "unavailable",
  16: "keyRejected",
};

/** What the text of a refusal says more exactly than its code. */
const BY_TEXT: readonly (readonly [RegExp, Failure])[] = [
  [/without a payment method/i, "machineLimit"],
  [/payment method|credits/i, "planRequired"],
  [/already taken/i, "refused"],
  [/rate limit/i, "busy"],
  [/expired/i, "keyExpired"],
];

/** The statuses whose text may say more (`BY_TEXT`): a precondition, a limit, a refused key. */
const TOLD_BY_TEXT: ReadonlySet<number> = new Set([8, 9, 16]);

/** An answer without a gRPC part (something in front of the API), by its HTTP status. */
const BY_HTTP: Partial<Record<number, Failure>> = { 401: "keyRejected", 403: "keyMissingAction", 404: "notFound", 429: "busy" };

const GIB = 2 ** 30;
const SIZES: Record<Size, { vcpu: number; memory: number }> = {
  small: { vcpu: 2, memory: 8 * GIB },
  medium: { vcpu: 4, memory: 16 * GIB },
};

/** A shell that reads its script from its input, as the user `Exec` runs commands as. `Exec` starts a command in a mount
 * namespace of its own, which misses what is mounted later: the setup would never see the agents' user's `/run/user/…`
 * and couldn't start its services. So it runs in the machine's (process 1's). */
const SHELL = 'sudo -n nsenter --target 1 --mount sudo -n -H -u "$(id -un)" bash -s';

const call = (rpc: string, ...messages: Uint8Array[]): HttpRequest => ({
  method: "POST",
  path: `/boxd.api.v1.BoxdApi/${rpc}`,
  headers: { "content-type": "application/grpc-web+proto" },
  raw: frames(...messages),
});

/** A call that changes nothing. */
const read = (rpc: string, ...fields: Field[]): HttpRequest => ({ ...call(rpc, message(...fields)), reads: true });

/** A call about one machine (its id is field 1 of each of them). */
const about = (rpc: string, id: string) => call(rpc, message([1, id]));

const answerOf = (res: HttpResponse) => {
  const b = res.body as Partial<GrpcAnswer> | null;
  return Array.isArray(b?.messages) ? (b as GrpcAnswer) : null;
};

const ok = (res: HttpResponse) => answerOf(res)?.status === 0;

const refusal = (code: Failure, detail: string, said: string): Outcome<never> => ({
  ok: false,
  code,
  detail,
  message: said,
  retryable: code === "busy" || code === "unavailable" || code === "badResponse",
  needsOwner: OWNER_FAILURES.has(code),
});

function failure(res: HttpResponse): Outcome<never> {
  const answer = answerOf(res);
  if (!answer) {
    const code = BY_HTTP[res.status] ?? (res.status >= 500 ? "unavailable" : res.status >= 400 ? "refused" : "badResponse");
    return refusal(code, `http${res.status}`, `boxd answered ${res.status}`);
  }
  // Cut off before it said how the call went: it may or may not have.
  if (answer.status === null) return refusal("unavailable", "cutOff", "boxd's answer was cut off");
  const told = TOLD_BY_TEXT.has(answer.status) ? BY_TEXT.find(([words]) => words.test(answer.message))?.[1] : undefined;
  return refusal(told ?? BY_GRPC[answer.status] ?? "refused", `grpc${answer.status}`, answer.message || `boxd answered ${answer.status}`);
}

const badResponse = () => refusal("badResponse", "badResponse", "boxd answered without a machine");

/** The answer's one message; null when there is none or it can't be read. */
function only(res: HttpResponse): Fields | null {
  const first = answerOf(res)?.messages[0];
  return first ? readMessage(first) : null;
}

/** A machine as boxd describes it (`GetVmResponse`): id 1, name 2, status 5. */
function described(m: Fields): ListedMachine | null {
  const id = text(m, 1);
  const state = STATES[text(m, 5)];
  return id && state ? { id, name: text(m, 2) || id, state } : null;
}

export const boxd: Driver = {
  id: "boxd",
  url: "https://boxd.sh:9443",
  /** `bxd_` and 43 letters and digits. */
  keyPattern: /^bxd_[A-Za-z0-9]{43}$/,

  /** Isolated: it reaches none of the organization's other machines, and boxd's own CLI and sign-ins aren't on it. boxd
   * takes no idempotency key, but a name is taken once: a create sent twice makes one machine. */
  create: (spec) => {
    const { vcpu, memory } = SIZES[spec.size];
    return call("CreateVm", message([1, spec.name.toLowerCase()], [8, message([1, vcpu], [2, memory])], [12, true], [14, message([1, "codync"], [2, "cloud"])]));
  },
  get: (id) => read("GetVm", [1, id]),
  /** A hibernate: memory and processes kept. */
  sleep: (id) => about("HibernateVm", id),
  wake: (id) => about("WakeVm", id),
  destroy: (id) => about("DestroyVm", id),
  /** A boxd sign-in on its own address (the proxy without a name, which a create can't set). */
  protect: (id) => call("SetProxyAuth", message([1, id], [3, "on"])),
  /** `SHELL`, then the script as its input. */
  setup: (machine, setup) => call("Exec", message([4, SHELL], [5, machine.id]), message([1, setupCommand(setup)], [2, true])),
  list: {
    request: () => read("ListVms"),
    read(res) {
      if (!ok(res)) return failure(res);
      const answer = only(res);
      if (!answer) return badResponse();
      const machines = inner(answer, 1).map(described).filter((m) => m !== null);
      return { ok: true, value: machines.filter((m) => m.state !== "deleted") };
    },
  },
  checkKey: () => read("Whoami"),
  /** A key belongs to one organization and can't make keys, pay or change who is in it. */
  checkAdmin: () => null,

  /** A machine (`GetVm`), a create's answer (the machine in field 9, or only its id and its status in field 6), or the
   * empty answer of a hibernate and a wake: `starting`, as only a wake's state is ever read from it. */
  machine(res) {
    if (!ok(res)) return failure(res);
    const answer = only(res);
    if (!answer) return badResponse();
    if (answer.size === 0) return { ok: true, value: { provider: "boxd", id: "", state: "starting" } };
    const made = inner(answer, 9)[0];
    const found = described(made ?? answer);
    const machine: Machine = { provider: "boxd", id: found?.id ?? text(answer, 1), state: found?.state ?? STATES[text(answer, 6)]! };
    return machine.id && machine.state ? { ok: true, value: machine } : badResponse();
  },
  /** An `Exec` worked only when its command exited 0: its last message says so (field 6; 0 isn't sent). */
  done(res) {
    if (!ok(res)) return failure(res);
    const last = readMessage(answerOf(res)!.messages.at(-1) ?? new Uint8Array());
    const exit = last?.get(6)?.at(-1);
    return typeof exit === "number" && exit !== 0 ? exited(exit) : { ok: true, value: null };
  },
  deleted: (res) => (ok(res) || answerOf(res)?.status === 5 ? { ok: true, value: null } : failure(res)),
  isAdmin: () => null,
};
