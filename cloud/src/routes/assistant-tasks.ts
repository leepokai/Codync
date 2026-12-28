// The MCP Tasks extension on the connector (§7.9): a computer answers a declaring client's work as a task, whose id
// here is `<computer id>.<the computer's task id>`, so `tasks/get`, `tasks/update` and `tasks/cancel` reach the
// computer that holds it. `subscriptions/listen` answers with an SSE stream that stays open: the Worker holds a
// WebSocket to each computer's relay DO, which hibernates between the changes its host pushes (`assistant.task`);
// a Worker waiting on a stream costs no CPU, and the DO is billed only while it handles a change. Every minute the
// Worker renews the host's watch, which also makes up for changes lost while the host was reconnecting.

import { randomId } from "../auth";
import type { Ctx } from "./common";

export const TASKS = "io.modelcontextprotocol/tasks";
const CAPABILITIES = "io.modelcontextprotocol/clientCapabilities";
const SUBSCRIPTION = "io.modelcontextprotocol/subscriptionId";
/** A computer's task ids: 64 hex digits. */
const ID = /^(.+)\.([0-9a-f]{64})$/;
/** Tasks one stream follows at most (the host's limit too). */
const MAX_TASKS = 32;
const KEEPALIVE_MS = 25_000;
const RENEW_MS = 60_000;

export interface Computer {
  id: string;
  name: string;
  online: number;
  last_seen_at: number | null;
}

/** How the connector reaches a computer's host (`assistant.ts`'s `ask`). */
export type Ask = (computer: Computer, tool: string, args: Record<string, unknown>) => Promise<unknown>;

/** A failure as a JSON-RPC error: what `tasks/*` and `subscriptions/listen` answer with. */
export class RpcError extends Error {
  constructor(
    readonly code: number,
    message: string,
    readonly data?: unknown,
  ) {
    super(message);
  }
}

/** Whether the request's `_meta` declares the extension: only then may an answer be a task. */
export function declared(meta: unknown): boolean {
  const caps = (meta as Record<string, unknown> | undefined)?.[CAPABILITIES] as { extensions?: Record<string, unknown> } | undefined;
  const ext = caps?.extensions?.[TASKS];
  return !!ext && typeof ext === "object";
}

export const missing = () =>
  new RpcError(-32021, "Missing required client capability", { requiredCapabilities: { extensions: { [TASKS]: {} } } });

/** A computer's task, as the client names it. */
export function wrapped(computer: Computer, task: Record<string, unknown>): Record<string, unknown> {
  return { ...task, taskId: `${computer.id}.${String(task.taskId)}` };
}

/** The computer and its own id for task `id`, if it is one of `computers`. */
function unwrap(computers: Computer[], id: unknown): [Computer, string] | null {
  const m = typeof id === "string" ? ID.exec(id) : null;
  const computer = m && computers.find((x) => x.id === m[1]);
  return computer ? [computer, m[2]!] : null;
}

/** A host's refusal: an unknown task or a bad request is `-32602`. */
function refused(e: unknown): RpcError {
  const message = e instanceof Error ? e.message : String(e);
  const invalid = message.includes("(code: not_found)") || message.includes("(code: invalid_request)");
  return new RpcError(invalid ? -32602 : -32603, message);
}

/** `tasks/get`, `tasks/update` or `tasks/cancel`. */
export async function method(method: string, params: Record<string, unknown>, computers: Computer[], ask: Ask): Promise<Record<string, unknown>> {
  if (!declared(params._meta)) throw missing();
  const found = unwrap(computers, params.taskId);
  if (!found) throw new RpcError(-32602, "Failed to retrieve task: Task not found");
  const [computer, taskId] = found;
  const [tool, args] =
    method === "tasks/get"
      ? ["tasks_get", { taskId }]
      : method === "tasks/update"
        ? ["tasks_update", { taskId, inputResponses: params.inputResponses }]
        : ["tasks_cancel", { taskId }];
  let result: unknown;
  try {
    result = await ask(computer, tool, args);
  } catch (e) {
    throw refused(e);
  }
  const answer = (result ?? {}) as Record<string, unknown>;
  return method === "tasks/get" ? wrapped(computer, answer) : {};
}

type Task = Record<string, unknown> & { taskId: string; status?: string };

const ended = (t: Task) => t.status === "completed" || t.status === "cancelled" || t.status === "failed";

/** What a client already got of a task: a change of any of it is sent again. */
const fingerprint = (t: Task) => JSON.stringify([t.status, t.lastUpdatedAt, t.statusMessage, Object.keys((t.inputRequests as object) ?? {})]);

/**
 * `subscriptions/listen` (request `id`): an SSE stream that acknowledges the task ids among
 * `params.notifications.taskIds` that are the assistant's, sends each one's state, then every change as it happens,
 * and ends with the listen's result once they have all ended (or when the client closes it).
 */
export async function listen(
  c: Ctx,
  id: unknown,
  params: Record<string, unknown>,
  computers: Computer[],
  ask: Ask,
  cors: Record<string, string>,
): Promise<Response> {
  const asked = (params.notifications as { taskIds?: unknown } | undefined)?.taskIds;
  const wanted = Array.isArray(asked) ? asked.filter((t): t is string => typeof t === "string").slice(0, MAX_TASKS) : [];
  if (wanted.length && !declared(params._meta)) throw missing();
  const byComputer = new Map<Computer, string[]>();
  for (const taskId of wanted) {
    const found = unwrap(computers, taskId);
    if (found) byComputer.set(found[0], [...(byComputer.get(found[0]) ?? []), found[1]]);
  }
  const { readable, writable } = new TransformStream<Uint8Array, Uint8Array>();
  const writer = writable.getWriter();
  const encoder = new TextEncoder();
  const meta = { [SUBSCRIPTION]: id };
  let open = true;
  const write = (chunk: string) => {
    if (!open) return;
    writer.write(encoder.encode(chunk)).catch(() => close());
  };
  const event = (msg: Record<string, unknown>) => write(`event: message\ndata: ${JSON.stringify({ jsonrpc: "2.0", ...msg })}\n\n`);
  const sent = new Map<string, string>();
  const live = new Set<string>();
  const sockets: WebSocket[] = [];
  const timers: ReturnType<typeof setInterval>[] = [];
  let acknowledged = false;
  const held: Task[] = [];
  let ended_: () => void = () => {};
  // Keeps the Worker on the stream until it ends: the client closing it shows as a failed write.
  c.exec.waitUntil(new Promise<void>((resolve) => (ended_ = resolve)));
  const response = new Response(readable, {
    headers: { ...cors, "Content-Type": "text/event-stream", "Cache-Control": "no-cache", "X-Accel-Buffering": "no" },
  });

  /** Sends `task` (a computer's, already named for the client) unless the client has it as it is. */
  const notify = (task: Task) => {
    if (!acknowledged) return void held.push(task);
    if (!live.has(task.taskId)) return;
    const print = fingerprint(task);
    if (sent.get(task.taskId) === print) return;
    sent.set(task.taskId, print);
    event({ method: "notifications/tasks", params: { ...task, _meta: meta } });
    if (ended(task)) live.delete(task.taskId);
    if (!live.size) finish();
  };
  function finish() {
    event({ id, result: { resultType: "complete", _meta: meta } });
    close();
  }
  function close() {
    if (!open) return;
    open = false;
    for (const t of timers) clearInterval(t);
    for (const ws of sockets) {
      try {
        ws.close(1000, "done");
      } catch {
        // Already closed.
      }
    }
    writer.close().catch(() => {});
    ended_();
  }

  /**
   * Asks a computer to follow (or keep following) its share of the tasks; its answer is where each stands, and the
   * ids that are no longer the assistant's tasks (`gone`, by their ids here).
   */
  const register = async (computer: Computer, sub: string, ids: string[]) => {
    const r = (await ask(computer, "tasks_listen", { sub, tasks: ids })) as { tasks?: Task[]; gone?: unknown[] };
    const gone = (r.gone ?? []).filter((g): g is string => typeof g === "string").map((g) => `${computer.id}.${g}`);
    return { tasks: (r.tasks ?? []).map((t) => wrapped(computer, t) as Task), gone };
  };
  /** Stops following tasks that are no longer the assistant's: the stream ends once none is left. */
  const drop = (gone: string[]) => {
    for (const g of gone) live.delete(g);
    if (open && acknowledged && !live.size) finish();
  };

  const joined = await Promise.all(
    [...byComputer].map(async ([computer, ids]) => {
      const sub = randomId("", 24);
      // Listening first: no change between the computer's answer and the socket is missed.
      const ws = await socket(c, computer, sub, (task) => notify(wrapped(computer, task) as Task));
      if (ws) sockets.push(ws);
      const { tasks } = await register(computer, sub, ids).catch(() => ({ tasks: [] as Task[] }));
      return { computer, sub, ids, tasks };
    }),
  );
  for (const { tasks } of joined) for (const t of tasks) live.add(t.taskId);
  event({
    method: "notifications/subscriptions/acknowledged",
    params: { _meta: meta, notifications: wanted.length ? { taskIds: [...live] } : {} },
  });
  acknowledged = true;
  const first = [...joined.flatMap((j) => j.tasks), ...held.splice(0)];
  if (!live.size) {
    finish();
    return response;
  }
  for (const t of first) notify(t);
  if (!open) return response;

  timers.push(
    setInterval(() => {
      write(": keepalive\n\n");
      for (const ws of sockets) {
        try {
          ws.send('{"t":"ping"}');
        } catch {
          // The DO let it go: the renewal below finds out.
        }
      }
    }, KEEPALIVE_MS),
  );
  timers.push(
    setInterval(() => {
      for (const j of joined) {
        const still = j.ids.filter((hostId) => live.has(`${j.computer.id}.${hostId}`));
        if (!still.length) continue;
        register(j.computer, j.sub, still).then(({ tasks, gone }) => {
          tasks.forEach(notify);
          drop(gone);
        }, () => {});
      }
    }, RENEW_MS),
  );
  return response;
}

/** The relay DO's end of a stream for `sub` on `computer`, handing each pushed task to `onTask`. */
async function socket(c: Ctx, computer: Computer, sub: string, onTask: (task: Record<string, unknown>) => void): Promise<WebSocket | null> {
  const res = await c.env.RELAY.get(c.env.RELAY.idFromName(computer.id)).fetch(
    new Request(`https://do/internal/listen?sub=${sub}`, { headers: { "X-Codync-Internal": "1", Upgrade: "websocket" } }),
  );
  const ws = res.webSocket;
  if (!ws) return null;
  ws.accept();
  ws.addEventListener("message", (e) => {
    if (typeof e.data !== "string") return;
    try {
      const msg = JSON.parse(e.data) as { task?: unknown };
      if (msg.task && typeof msg.task === "object") onTask(msg.task as Record<string, unknown>);
    } catch {
      // Not ours.
    }
  });
  return ws;
}
