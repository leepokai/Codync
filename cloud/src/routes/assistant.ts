// The Codync connector for the user's cloud assistant (ChatGPT, Claude…) at mcp.codync.dev (§7.9): an MCP
// server over Streamable HTTP (JSON answers, no sessions, no server stream) for stateless clients
// (2026-07-28) and `initialize` ones alike. Clerk is its authorization server, so an assistant signs in
// with the Codync account and gets a token for this server's URL alone. Tool calls go to the account's computers over
// their relay sockets, and only a computer whose user turned cloud assistants on answers them. Unlike the
// device channel, the cloud sees these calls.

import type { Answer } from "../host-calls";
import { accountDeleted, assistantView, register, rename, type AssistantRow } from "../assistant-clients";
import { verifyAssistant } from "../auth";
import { type Call, current, forOldHost, THREAD_SEND } from "./assistant-renamed";
import * as tasks from "./assistant-tasks";
import type { Computer } from "./assistant-tasks";
import { ALL_TOOLS, type Assistant, FAN_OUT, INBOX_WAIT_MAX_SECS } from "./assistant-tools";
import { ApiError, type Ctx } from "./common";

/** Newest first; the first takes no `initialize` (every request names its version). */
const PROTOCOLS = ["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"];
const LEGACY = PROTOCOLS.slice(1);
const VERSION_KEY = "io.modelcontextprotocol/protocolVersion";
const SERVER_INFO = { name: "codync", title: "Codync", version: "2", websiteUrl: "https://codync.dev" };
/** The tool list is the same for everyone and changes only with a deploy. */
const TOOLS_TTL_MS = 3_600_000;
const SCOPES = ["profile", "email"];
/** Tools and the Tasks extension: work that runs on answers a declaring client with a task it polls or listens to. */
const CAPABILITIES = { tools: {}, extensions: { [tasks.TASKS]: {} } };
const DOCS = "https://codync.dev/docs/cloud-assistants";
const WHOAMI_NOTE =
  "Your address in the user's Codync account, the same on every computer: bots' chats show you by label. The user " +
  "can rename or forget you on the Network page in Codync.";

const INSTRUCTIONS =
  "Codync connects you to the user's own coding bots, running on their computers. Use list_bots to find one, " +
  "send_message (to bot:<id>) to give it a self-contained task, and check_inbox to collect its answer, with the letters the user's " +
  "bots and coding agents write to your address (whoami). Bots work in their own folders with their own tools and " +
  "can take minutes: after messaging one, tell the user what you asked for and call check_inbox when they come back " +
  "or ask, instead of waiting in a loop. Every result says how many letters wait for you (unread). To run a coding agent yourself, " +
  "call worker_capabilities (what the user lets you do on that computer: Auto unless they changed it there), " +
  "then thread_launch, thread_wait and thread_read, send_message (to thread:<taskId>) to ask it something, and " +
  "thread_update to change its work. When your client handles MCP tasks, starting work answers with a " +
  "task your client follows, so you needn't wait in a loop. Approvals are always the user's, in Codync. These calls pass " +
  "through the Codync cloud, which can read them: they are not end-to-end encrypted.";

const CORS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Authorization, Content-Type, Mcp-Protocol-Version, Mcp-Session-Id",
  "Access-Control-Expose-Headers": "WWW-Authenticate",
};

const json = (v: unknown, status = 200, headers: Record<string, string> = {}) =>
  Response.json(v, { status, headers: { ...CORS, ...headers } });

/** A tool's own failure: the assistant sees it as the tool's answer (`isError`). */
class ToolError extends Error {}

export const assistantPreflight = async () => new Response(null, { status: 204, headers: CORS });

/** Protected resource metadata (RFC 9728): Clerk issues the tokens. */
export const resourceMetadata = async (c: Ctx) =>
  json({
    resource: `${c.url.origin}/mcp`,
    authorization_servers: [c.env.CLERK_ISSUER],
    scopes_supported: SCOPES,
    bearer_methods_supported: ["header"],
    resource_name: "Codync",
    resource_documentation: DOCS,
  });

/** Clerk's own metadata, for clients that still look for it on this host. */
export async function authServerMetadata(c: Ctx) {
  const res = await fetch(`${c.env.CLERK_ISSUER}/.well-known/oauth-authorization-server`, { cf: { cacheTtl: 3600 } });
  if (!res.ok) throw new ApiError("internal", "The sign-in service didn't answer");
  return json(await res.json());
}

/** The account the request's token stands for, or `null` and the challenge that says where to sign in. */
async function signedIn(c: Ctx): Promise<[Assistant, null] | [null, Response]> {
  const user = await verifyAssistant(c.req, c.env, `${c.url.origin}/mcp`);
  if (user) return [user, null];
  const metadata = `${c.url.origin}/.well-known/oauth-protected-resource/mcp`;
  const challenge = `Bearer resource_metadata="${metadata}", scope="${SCOPES.join(" ")}"`;
  return [null, json({ error: "invalid_token" }, 401, { "WWW-Authenticate": challenge })];
}

/** No server-to-client stream: everything is a POST with its JSON answer. */
export async function mcpStream(c: Ctx): Promise<Response> {
  const [, refused] = await signedIn(c);
  return refused ?? new Response(null, { status: 405, headers: { ...CORS, Allow: "POST" } });
}

export async function mcp(c: Ctx): Promise<Response> {
  const [who, refused] = await signedIn(c);
  if (refused) return refused;
  if (c.env.ASSISTANT_LIMITER && !(await c.env.ASSISTANT_LIMITER.limit({ key: who.user })).success) {
    return json({ error: "rate_limited" }, 429, { "Retry-After": "60" });
  }
  let msg: { id?: unknown; method?: unknown; params?: Record<string, unknown> };
  try {
    msg = JSON.parse(new TextDecoder().decode(c.raw));
  } catch {
    return json(failure(null, -32700, "Parse error"));
  }
  if (!msg || typeof msg !== "object" || Array.isArray(msg)) return json(failure(null, -32600, "Invalid request"));
  // A notification or a response: nothing to answer.
  if (msg.id === undefined || msg.method === undefined) return new Response(null, { status: 202, headers: CORS });
  const id = msg.id;
  const meta = msg.params?._meta as Record<string, unknown> | undefined;
  const version = meta?.[VERSION_KEY] ?? c.req.headers.get("MCP-Protocol-Version");
  if (msg.method !== "initialize" && typeof version === "string" && !PROTOCOLS.includes(version)) {
    return json(failure(id, -32022, "Unsupported protocol version", { supported: PROTOCOLS, requested: version }));
  }
  switch (msg.method) {
    case "server/discover":
      return json(
        success(id, {
          supportedVersions: PROTOCOLS,
          capabilities: CAPABILITIES,
          instructions: INSTRUCTIONS,
          ttlMs: TOOLS_TTL_MS,
          cacheScope: "public",
        }),
      );
    case "initialize": {
      const asked = msg.params?.protocolVersion;
      return json(
        success(id, {
          protocolVersion: typeof asked === "string" && LEGACY.includes(asked) ? asked : LEGACY[0],
          capabilities: CAPABILITIES,
          serverInfo: SERVER_INFO,
          instructions: INSTRUCTIONS,
        }),
      );
    }
    case "ping":
      return json(success(id, {}));
    case "tools/list":
      return json(success(id, { tools: ALL_TOOLS, ttlMs: TOOLS_TTL_MS, cacheScope: "public" }));
    case "tools/call": {
      const asked = msg.params?.arguments ?? {};
      if (typeof asked !== "object" || Array.isArray(asked)) return json(failure(id, -32602, "arguments must be an object"));
      const { tool: name, args } = current(msg.params?.name, asked as Record<string, unknown>);
      if (typeof name !== "string" || !(name === THREAD_SEND || ALL_TOOLS.some((t) => t.name === name))) return json(failure(id, -32602, `Unknown tool: ${name}`));
      try {
        // A token issued before the account was deleted still verifies until it expires: it gets nothing.
        if (await accountDeleted(c.env, who.user)) return json(failure(id, -32001, "This Codync account was deleted."));
        // Its address on the account, given on its first call.
        const me = await register(c.env, who.user, who.client, c.now);
        // A client that declares the Tasks extension on this call may get a task for work that runs on.
        const declared = tasks.declared(meta);
        const result = await tool(c, who, me, name, args, declared);
        if (declared && (result as { resultType?: unknown } | null)?.resultType === "task") {
          return json(success(id, result as Record<string, unknown>));
        }
        return json(success(id, { content: [{ type: "text", text: JSON.stringify(result) }] }));
      } catch (e) {
        if (!(e instanceof ToolError)) throw e;
        return json(success(id, { content: [{ type: "text", text: e.message }], isError: true }));
      }
    }
    case "tasks/get":
    case "tasks/update":
    case "tasks/cancel":
    case "subscriptions/listen":
      return taskMethod(c, who, id, msg.method as string, msg.params ?? {});
    default:
      return json(failure(id, -32601, "Method not found"));
  }
}

/** The Tasks extension's methods, on the computer that holds each task (`assistant-tasks.ts`). */
async function taskMethod(c: Ctx, who: Assistant, id: unknown, method: string, params: Record<string, unknown>): Promise<Response> {
  try {
    if (await accountDeleted(c.env, who.user)) return json(failure(id, -32001, "This Codync account was deleted."));
    const me = await register(c.env, who.user, who.client, c.now);
    const computers = await accountComputers(c, who.user);
    const askHost: tasks.Ask = (computer, tool, args) => ask(c, computer, who, me, tool, args);
    if (method === "subscriptions/listen") return await tasks.listen(c, id, params, computers, askHost, CORS);
    return json(success(id, await tasks.method(method, params, computers, askHost)));
  } catch (e) {
    if (e instanceof tasks.RpcError) return json(failure(id, e.code, e.message, e.data));
    throw e;
  }
}

async function accountComputers(c: Ctx, user: string): Promise<Computer[]> {
  const { results } = await c.env.DB.prepare(
    "SELECT id, name, online, last_seen_at FROM computers WHERE owner_user_id = ? AND status = 'active' ORDER BY claimed_at",
  )
    .bind(user)
    .all<Computer>();
  return results;
}

/** Every result is complete (no follow-up rounds) and names this server. */
const success = (id: unknown, result: Record<string, unknown>) => ({
  jsonrpc: "2.0",
  id,
  result: { resultType: "complete", _meta: { "io.modelcontextprotocol/serverInfo": SERVER_INFO }, ...result },
});
const failure = (id: unknown, code: number, message: string, data?: unknown) => ({
  jsonrpc: "2.0",
  id,
  error: data === undefined ? { code, message } : { code, message, data },
});

async function tool(
  c: Ctx,
  who: Assistant,
  me: AssistantRow,
  name: string,
  args: Record<string, unknown>,
  declared: boolean,
): Promise<unknown> {
  const user = who.user;
  if (name === "whoami") return whoami(me);
  if (name === "set_name") {
    const done = await rename(c.env, user, who.client, typeof args.name === "string" ? args.name.slice(0, 200) : "");
    if (!done.ok) throw new ToolError(done.error);
    return whoami(done.assistant);
  }
  const all = await accountComputers(c, user);
  if (name === "list_computers") {
    return { computers: all.map((x) => ({ name: x.name, online: !!x.online, lastSeenAt: x.last_seen_at })) };
  }
  if (!all.length) throw new ToolError("No computer is in this Codync account yet: sign in to Codync on a computer first.");
  // Every other tool (`mcp` takes only listed ones) is the computer's to answer.
  const { computer: wanted, ...rest } = args;
  const online = all.filter((x) => x.online);
  if (name === "check_inbox") return checkInbox(c, who, me, wanted === undefined ? online : [pick(all, online, wanted)], rest);
  // Every online computer answers a listing that names none; anything that changes things needs one computer.
  if (wanted === undefined && FAN_OUT.has(name) && online.length > 1) {
    const computers = await askEach(c, online, who, me, name, rest);
    return { computers, ...unread(me, computers) };
  }
  return ask(c, pick(all, online, wanted), who, me, name, rest, declared);
}

const whoami = (me: AssistantRow) => ({ ...assistantView(me), shown: `${me.address}@cloud`, note: WHOAMI_NOTE });

type Slot = { computer: string; error?: string; failed?: Failure; unread?: number; [key: string]: unknown };

/** Asks every computer in `computers` at once: each one's answer, or why it has none, in its slot. */
const askEach = (c: Ctx, computers: Computer[], who: Assistant, me: AssistantRow, name: string, args: Record<string, unknown>) =>
  Promise.all(
    computers.map((x): Promise<Slot> =>
      ask(c, x, who, me, name, args).then(
        (result) => ({ computer: x.name, ...(result as object) }),
        (e: Error) => ({ computer: x.name, error: e.message, ...(e instanceof HostError ? { failed: e.failure } : {}) }),
      ),
    ),
  );

/** How many letters wait over the computers that answered: a call to one can't see the others'. */
function unread(me: AssistantRow, slots: Slot[]): { unread?: number; inbox?: string } {
  const n = slots.reduce((sum, s) => sum + (typeof s.unread === "number" ? s.unread : 0), 0);
  return n ? { unread: n, inbox: `${n} letter(s) waiting for ${me.address}@cloud on these computers: call check_inbox` } : {};
}

/** `check_inbox`: every one of `computers` reads its own mailbox for this assistant at once, waiting at most
 * `INBOX_WAIT_MAX_SECS` (the relay's call allows 10). One cursor confirms them all: each host keeps only its own. */
async function checkInbox(c: Ctx, who: Assistant, me: AssistantRow, computers: Computer[], args: Record<string, unknown>) {
  if (!computers.length) throw new ToolError("None of the user's computers is online: letters wait there until one is.");
  const waitSecs = Math.min(Math.max(Number(args.waitSecs) || 0, 0), INBOX_WAIT_MAX_SECS);
  const cursor = typeof args.cursor === "string" ? args.cursor.slice(0, 2048) : undefined;
  const slots = await askEach(c, computers, who, me, "check_inbox", { waitSecs, ...(cursor ? { cursor } : {}) });
  for (const s of slots) {
    if (s.failed) console.log(JSON.stringify({ msg: "check_inbox failed on a computer", failure: s.failed }));
    // Said once for the whole answer.
    delete s.you;
    delete s.note;
  }
  const cursors = slots.map((s) => s.cursor).filter((x): x is string => typeof x === "string");
  return {
    computers: slots,
    ...(cursors.length ? { cursor: cursors.join(","), note: "Pass cursor to your next check_inbox to confirm these letters." } : {}),
    you: `${me.address}@cloud`,
    ...unread(me, slots),
  };
}

function pick(all: Computer[], online: Computer[], wanted: unknown): Computer {
  const names = (list: Computer[]) => list.map((x) => x.name).join(", ");
  if (typeof wanted === "string" && wanted) {
    const hit = all.find((x) => x.name.toLowerCase() === wanted.toLowerCase() || x.id === wanted);
    if (!hit) throw new ToolError(`No computer called ${wanted} in this account: ${names(all)}.`);
    return hit;
  }
  if (all.length === 1) return all[0]!;
  if (online.length === 1) return online[0]!;
  throw new ToolError(
    online.length ? `Say which computer: ${names(online)}.` : `None of the user's computers is online: ${names(all)}.`,
  );
}

async function ask(
  c: Ctx,
  computer: Computer,
  who: Assistant,
  me: AssistantRow,
  tool: string,
  args: Record<string, unknown>,
  declared = false,
): Promise<unknown> {
  const call = async (sent: Call): Promise<Answer> => {
    const res = await c.env.RELAY.get(c.env.RELAY.idFromName(computer.id)).fetch(
      new Request("https://do/internal/assistant", {
        method: "POST",
        headers: { "X-Codync-Internal": "1" },
        body: JSON.stringify({ user: who.user, client: who.client, address: me.address, label: me.label, ...sent, tasks: declared }),
      }),
    );
    return res.json();
  };
  const unknown = (a: Answer, name: string) => !a.ok && !!a.error?.startsWith(`unknown tool: ${name}`);
  let a = await call({ tool, args });
  // Asked again under the tool's old name: a computer that doesn't know the tool has done nothing with the call.
  const old = unknown(a, tool) ? forOldHost(tool, args) : null;
  if (old && "refused" in old) throw new ToolError(old.refused);
  if (old) a = await call(old);
  // A task is named for the client with its computer, so the task methods find their way back.
  const result = a.result as { resultType?: unknown; taskId?: unknown } | undefined;
  if (a.ok && result?.resultType === "task") return tasks.wrapped(computer, result as Record<string, unknown>);
  if (a.ok) return a.result;
  if (a.code === "offline") {
    throw new HostError("offline", `${computer.name} is offline: Codync isn't running there, or it can't reach the internet.`);
  }
  if (a.code === "timeout") {
    throw new HostError(
      "timeout",
      `${computer.name} didn't answer. Its Codync may be too old for cloud assistants: update it, then turn them on there (Cloud assistants in its Codync settings, or codync-host cloud --assistants on).`,
    );
  }
  // A Codync from before the worker tools (or the mailboxes) doesn't know them.
  if (unknown(a, old?.tool ?? tool)) {
    throw new HostError("old_host", `${computer.name}'s Codync is too old for ${tool}: update Codync on ${computer.name}, then try again.`);
  }
  throw new ToolError(a.error ?? "Refused");
}

/** Why a computer gave no answer, as the logs count it. */
type Failure = "offline" | "timeout" | "old_host";

class HostError extends ToolError {
  constructor(
    readonly failure: Failure,
    message: string,
  ) {
    super(message);
  }
}
