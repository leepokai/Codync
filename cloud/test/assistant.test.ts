// The cloud assistant's MCP connector (§7.9): OAuth discovery, token checks, MCP methods and tool calls
// that reach the account's computers over their relay sockets.

import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { domainOf, handle, nameFor } from "../src/assistant-clients";
import { HostCalls } from "../src/host-calls";
import { call, clerkToken, deliverClerk, env, hostSocket, newHost, ORIGIN, type Json, type Sock, type TestHost } from "./helpers";

const oauthToken = (sub: string, aud = `${ORIGIN}/mcp`, client = "https://assistant.example/client.json") =>
  clerkToken(sub, { aud, client_id: client, scope: "profile email", jti: "oat_test" }, "at+jwt");
const CHATGPT = "https://chatgpt.com/oauth/abc/client.json";
const CLAUDE = "https://claude.ai/oauth/mcp-oauth-client-metadata";

let next = 0;
async function rpc(token: string | null, method: string, params?: unknown) {
  const res = await SELF.fetch(`${ORIGIN}/mcp`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "application/json, text/event-stream", ...(token ? { Authorization: `Bearer ${token}` } : {}) },
    body: JSON.stringify({ jsonrpc: "2.0", id: ++next, method, params }),
  });
  return { status: res.status, headers: res.headers, body: res.status === 200 ? ((await res.json()) as Json) : null };
}

/** A tool call's answer: the parsed result, or the error text the assistant sees. */
async function callTool(token: string, name: string, args: Record<string, unknown> = {}) {
  const r = await rpc(token, "tools/call", { name, arguments: args });
  const { content, isError } = r.body.result;
  return isError ? { error: content[0].text as string } : { result: JSON.parse(content[0].text) as Json };
}

/** A registered computer owned by `userId`, named `name`. */
async function owned(userId: string, name: string): Promise<TestHost> {
  const host = await newHost();
  await env.DB.batch([
    env.DB.prepare("INSERT OR IGNORE INTO accounts(user_id, email, created_at) VALUES (?, NULL, ?)").bind(userId, Date.now()),
    env.DB.prepare("UPDATE computers SET owner_user_id = ?, name = ?, claimed_at = ? WHERE id = ?").bind(userId, name, Date.now(), host.cid),
  ]);
  return host;
}

/** The host answers the next cloud assistant call with `answer`; returns the call it got. */
async function answers(ws: Sock, answer: Record<string, unknown>): Promise<Json> {
  const call = await ws.nextT("assistant.call");
  ws.send({ t: "assistant.result", id: call.id, ...answer });
  return call;
}

describe("discovery and sign-in", () => {
  it("points assistants at Clerk to sign in", async () => {
    for (const path of ["/.well-known/oauth-protected-resource", "/.well-known/oauth-protected-resource/mcp"]) {
      const meta = (await (await SELF.fetch(ORIGIN + path)).json()) as Json;
      expect(meta.resource).toBe(`${ORIGIN}/mcp`);
      expect(meta.authorization_servers).toEqual([env.CLERK_ISSUER]);
    }
    const preflight = await SELF.fetch(`${ORIGIN}/mcp`, { method: "OPTIONS" });
    expect(preflight.status).toBe(204);
    expect(preflight.headers.get("Access-Control-Allow-Headers")).toContain("Authorization");
  });

  it("refuses a missing token, an app session token and one for another server, with the metadata's address", async () => {
    for (const token of [null, await clerkToken("user_session"), await oauthToken("user_session", "https://elsewhere.example/mcp")]) {
      const r = await rpc(token, "tools/list");
      expect(r.status).toBe(401);
      expect(r.headers.get("WWW-Authenticate")).toBe(
        `Bearer resource_metadata="${ORIGIN}/.well-known/oauth-protected-resource/mcp", scope="profile email"`,
      );
    }
  });

  it("serves stateless clients", async () => {
    const token = await oauthToken("user_modern");
    const meta = { _meta: { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } };
    const found = (await rpc(token, "server/discover", meta)).body.result;
    expect(found).toMatchObject({ resultType: "complete", supportedVersions: expect.arrayContaining(["2026-07-28"]), capabilities: { tools: {} } });
    expect(found._meta["io.modelcontextprotocol/serverInfo"].name).toBe("codync");
    const listed = (await rpc(token, "tools/list", meta)).body.result;
    expect(listed).toMatchObject({ resultType: "complete", cacheScope: "public", ttlMs: expect.any(Number) });
    const old = await rpc(token, "tools/list", { _meta: { "io.modelcontextprotocol/protocolVersion": "1900-01-01" } });
    expect(old.body.error).toMatchObject({ code: -32022, data: { requested: "1900-01-01", supported: expect.arrayContaining(["2026-07-28"]) } });
  });

  it("answers initialize, ping and tools/list, and takes notifications", async () => {
    const token = await oauthToken("user_init");
    const init = await rpc(token, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "t", version: "1" } });
    expect(init.body.result.protocolVersion).toBe("2025-06-18");
    expect(init.body.result.capabilities).toEqual({ tools: {}, extensions: { "io.modelcontextprotocol/tasks": {} } });
    expect((await rpc(token, "initialize", { protocolVersion: "1999-01-01" })).body.result.protocolVersion).toBe("2025-11-25");
    expect((await rpc(token, "ping")).body.result.resultType).toBe("complete");
    const tools = (await rpc(token, "tools/list")).body.result.tools.map((t: Json) => t.name);
    expect(tools).toEqual([
      "list_computers", "whoami", "list_bots", "send_message", "check_inbox", "set_name", "read_replies", "worker_capabilities", "thread_list", "thread_launch",
      "thread_wait", "thread_read", "thread_steer", "thread_interrupt", "thread_pending", "routine_list",
      "routine_run", "workflow_list", "workflow_run",
    ]);
    const init2 = (await rpc(token, "initialize", { protocolVersion: "2025-06-18" })).body.result;
    expect(init2.instructions).toContain("not end-to-end encrypted");
    const note = await SELF.fetch(`${ORIGIN}/mcp`, {
      method: "POST",
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }),
    });
    expect(note.status).toBe(202);
    expect((await rpc(token, "tools/call", { name: "rm_rf" })).body.error.code).toBe(-32602);
    expect((await rpc(token, "resources/list")).body.error.code).toBe(-32601);
    expect((await SELF.fetch(`${ORIGIN}/mcp`)).status).toBe(401);
    expect((await SELF.fetch(`${ORIGIN}/mcp`, { headers: { Authorization: `Bearer ${token}` } })).status).toBe(405);
  });
});

describe("tool calls", () => {
  it("reach the account's computer and pass its answer or refusal back", async () => {
    const token = await oauthToken("user_one");
    expect((await callTool(token, "list_bots")).error).toContain("No computer is in this Codync account");
    const host = await owned("user_one", "desk");
    expect((await callTool(token, "list_computers")).result.computers).toEqual([{ name: "desk", online: false, lastSeenAt: null }]);
    expect((await callTool(token, "list_bots")).error).toBe("desk is offline: Codync isn't running there, or it can't reach the internet.");

    const ws = await hostSocket(host);
    const listing = callTool(token, "list_bots", { query: "review" });
    const call = await answers(ws, { ok: true, result: { bots: [{ id: "b1", name: "Reviewer" }], total: 1 } });
    expect(call).toMatchObject({ t: "assistant.call", user: "user_one", tool: "list_bots", args: { query: "review" } });
    expect((await listing).result).toEqual({ bots: [{ id: "b1", name: "Reviewer" }], total: 1 });

    const refused = callTool(token, "send_message", { to: "bot:b1", text: "hi" });
    await answers(ws, { ok: false, error: "Cloud assistants are off on this computer." });
    expect((await refused).error).toBe("Cloud assistants are off on this computer.");

    // Another account's token never reaches this computer.
    expect((await callTool(await oauthToken("user_other"), "list_bots")).error).toContain("No computer");
    ws.ws.close();
  });

  it("asks every online computer for a listing, and which one for a message", async () => {
    const token = await oauthToken("user_two");
    const desk = await hostSocket(await owned("user_two", "desk"));
    const laptop = await hostSocket(await owned("user_two", "laptop"));
    await owned("user_two", "server");
    await expect.poll(async () => (await callTool(token, "list_computers")).result.computers.filter((c: Json) => c.online).length).toBe(2);

    const listing = callTool(token, "list_bots");
    await answers(desk, { ok: true, result: { bots: [{ id: "d" }] } });
    await answers(laptop, { ok: false, error: "Cloud assistants are off on this computer." });
    expect((await listing).result.computers).toEqual(
      expect.arrayContaining([
        { computer: "desk", bots: [{ id: "d" }] },
        { computer: "laptop", error: "Cloud assistants are off on this computer." },
      ]),
    );
    expect((await callTool(token, "send_message", { to: "bot:d", text: "hi" })).error).toBe("Say which computer: desk, laptop.");
    expect((await callTool(token, "send_message", { to: "bot:d", text: "hi", computer: "nas" })).error).toBe(
      "No computer called nas in this account: desk, laptop, server.",
    );
    const sent = callTool(token, "send_message", { to: "bot:d", text: "hi", computer: "Laptop" });
    const call = await answers(laptop, { ok: true, result: { requestId: "r1" } });
    expect(call).toMatchObject({ tool: "send_message", args: { to: "bot:d", text: "hi" } });
    expect((await sent).result).toEqual({ requestId: "r1" });
    desk.ws.close();
    laptop.ws.close();
  });

  it("asks every online computer only for what reads, names the assistant app, and says when a Codync is too old", async () => {
    const token = await oauthToken("user_three");
    const desk = await hostSocket(await owned("user_three", "desk"));
    const laptop = await hostSocket(await owned("user_three", "laptop"));
    await expect.poll(async () => (await callTool(token, "list_computers")).result.computers.filter((c: Json) => c.online).length).toBe(2);
    // A launch never fans out: it would start a thread on every computer.
    for (const name of ["thread_launch", "thread_send", "thread_steer", "routine_run", "workflow_run", "thread_pending"]) {
      expect((await callTool(token, name, { message: "x", botId: "b", taskId: "t" })).error).toBe("Say which computer: desk, laptop.");
    }
    const listing = callTool(token, "thread_list");
    const call = await answers(desk, { ok: true, result: { threads: [] } });
    expect(call).toMatchObject({ tool: "thread_list", client: "https://assistant.example/client.json", address: "assistant", label: "assistant.example" });
    await answers(laptop, { ok: true, result: { threads: [] } });
    expect((await listing).result.computers).toHaveLength(2);
    const old = callTool(token, "thread_launch", { message: "fix it", agent: "codex", computer: "desk" });
    await answers(desk, { ok: false, error: "unknown tool: thread_launch" });
    expect((await old).error).toBe("desk's Codync is too old for thread_launch: update Codync on desk, then try again.");
    desk.ws.close();
    laptop.ws.close();
  });

  it("ends a call whose host goes away", async () => {
    const token = await oauthToken("user_gone");
    const ws = await hostSocket(await owned("user_gone", "desk"));
    const listing = callTool(token, "list_bots");
    await ws.nextT("assistant.call");
    ws.ws.close();
    expect((await listing).error).toContain("desk is offline");
  });
});

describe("mailboxes", () => {
  it("asks every online computer for the inbox at once, names an old one's slot, caps the wait and passes the cursor on", async () => {
    const token = await oauthToken("user_inbox", undefined, CHATGPT);
    const desk = await hostSocket(await owned("user_inbox", "desk"));
    const laptop = await hostSocket(await owned("user_inbox", "laptop"));
    await expect.poll(async () => (await callTool(token, "list_computers")).result.computers.filter((c: Json) => c.online).length).toBe(2);
    const reading = callTool(token, "check_inbox", { waitSecs: 50, cursor: "a1,b1" });
    const call = await answers(desk, { ok: true, result: { count: 1, letters: "<<letter …>>", cursor: "a2", you: "chatgpt@cloud", unread: 2, note: "n" } });
    expect(call).toMatchObject({ tool: "check_inbox", client: CHATGPT, args: { waitSecs: 8, cursor: "a1,b1" } });
    await answers(laptop, { ok: false, error: "unknown tool: check_inbox" });
    const read = (await reading).result;
    expect(read.computers).toEqual(
      expect.arrayContaining([
        { computer: "desk", count: 1, letters: "<<letter …>>", cursor: "a2", unread: 2 },
        { computer: "laptop", error: "laptop's Codync is too old for check_inbox: update Codync on laptop, then try again.", failed: "old_host" },
      ]),
    );
    expect(read).toMatchObject({ cursor: "a2", you: "chatgpt@cloud", unread: 2 });
    // computer narrows it to one, still in the same shape.
    const one = callTool(token, "check_inbox", { computer: "laptop" });
    expect((await answers(laptop, { ok: true, result: { count: 0, letters: "No letters." } })).args).toEqual({ waitSecs: 0 });
    expect((await one).result.computers).toEqual([{ computer: "laptop", count: 0, letters: "No letters." }]);
    // Listings sum the unread hints of the computers that answered.
    const listing = callTool(token, "list_bots");
    await answers(desk, { ok: true, result: { bots: [], unread: 2 } });
    await answers(laptop, { ok: true, result: { bots: [], unread: 1 } });
    expect((await listing).result).toMatchObject({ unread: 3 });
    // An answer to a letter starts on the computer that holds it.
    expect((await callTool(token, "send_message", { to: "bot:b", text: "yes", replyTo: "l1" })).error).toBe("Say which computer: desk, laptop.");
    desk.ws.close();
    laptop.ws.close();
  });

  it("reaches a computer from before send_message by its old name, sending once", async () => {
    const token = await oauthToken("user_old_host");
    const ws = await hostSocket(await owned("user_old_host", "desk"));
    const sent = callTool(token, "send_message", { to: "bot:b1", text: "hi", replyTo: "l1" });
    expect(await answers(ws, { ok: false, error: "unknown tool: send_message" })).toMatchObject({
      tool: "send_message", args: { to: "bot:b1", text: "hi", replyTo: "l1" },
    });
    expect(await answers(ws, { ok: true, result: { requestId: "r1" } })).toMatchObject({
      tool: "message_bot", args: { botId: "b1", message: "hi", replyTo: "l1" },
    });
    expect((await sent).result).toEqual({ requestId: "r1" });
    // Any other refusal is the answer: nothing is sent again.
    const refused = callTool(token, "send_message", { to: "bot:b1", text: "hi" });
    await answers(ws, { ok: false, error: "b1 isn't open to you" });
    expect((await refused).error).toBe("b1 isn't open to you");
    // Nor is one the old tool would take without an option it doesn't know: it would run with no word of it.
    for (const option of [{ accessLimit: "read" }, { now: true }, { intent: "resume" }, { clientRequestId: "k" }]) {
      const dropped = callTool(token, "send_message", { to: "bot:b1", text: "hi", ...option });
      await answers(ws, { ok: false, error: "unknown tool: send_message" });
      expect((await dropped).error).toContain("only for a thread");
    }
    // One too old for either says so.
    const older = callTool(token, "send_message", { to: "bot:b1", text: "hi" });
    await answers(ws, { ok: false, error: "unknown tool: send_message" });
    await answers(ws, { ok: false, error: "unknown tool: message_bot" });
    expect((await older).error).toBe("desk's Codync is too old for send_message: update Codync on desk, then try again.");
    // A thread, by the bot its list names: with what the old tool called now, and never restarted unasked.
    const list = { threads: [{ botId: "b1", taskId: "t1", endedAt: null }, { botId: "b1", taskId: "t2", endedAt: 5 }], next: "9" };
    const thread = callTool(token, "send_message", { to: "thread:t1", text: "hi", now: true, clientRequestId: "k", accessLimit: "ask" });
    await answers(ws, { ok: false, error: "unknown tool: send_message" });
    expect(await answers(ws, { ok: true, result: list })).toMatchObject({ tool: "thread_list", args: { limit: 50 } });
    expect(await answers(ws, { ok: true, result: { entryId: "e1" } })).toMatchObject({
      tool: "thread_send", args: { botId: "b1", taskId: "t1", message: "hi", mode: "steer", clientRequestId: "k", accessLimit: "ask" },
    });
    expect((await thread).result).toEqual({ entryId: "e1" });
    // An option given as null is one left out, as a newer computer reads it.
    const blank = callTool(token, "send_message", { to: "thread:t1", text: "hi", replyTo: null, intent: null, now: null });
    await answers(ws, { ok: false, error: "unknown tool: send_message" });
    await answers(ws, { ok: true, result: list });
    expect(await answers(ws, { ok: true, result: { entryId: "e2" } })).toMatchObject({ tool: "thread_send", args: { taskId: "t1", message: "hi" } });
    expect((await blank).result).toEqual({ entryId: "e2" });
    const over = callTool(token, "send_message", { to: "thread:t2", text: "hi" });
    await answers(ws, { ok: false, error: "unknown tool: send_message" });
    await answers(ws, { ok: true, result: list });
    expect((await over).error).toContain('intent "resume"');
    const gone = callTool(token, "send_message", { to: "thread:t3", text: "hi" });
    await answers(ws, { ok: false, error: "unknown tool: send_message" });
    await answers(ws, { ok: true, result: list });
    expect(await answers(ws, { ok: true, result: { threads: [], next: null } })).toMatchObject({ args: { cursor: "9" } });
    expect((await gone).error).toContain("not_found");
    // Only an agent or a thread has an old form.
    const user = callTool(token, "send_message", { to: "user", text: "hi" });
    await answers(ws, { ok: false, error: "unknown tool: send_message" });
    expect((await user).error).toContain("too old for send_message");
    ws.ws.close();
  });

  it("takes an assistant's saved call to message_bot as send_message", async () => {
    const token = await oauthToken("user_old_list");
    const ws = await hostSocket(await owned("user_old_list", "desk"));
    const sent = callTool(token, "message_bot", { botId: "b1", message: "hi", computer: "desk" });
    expect(await answers(ws, { ok: true, result: { requestId: "r1" } })).toMatchObject({
      tool: "send_message", args: { to: "bot:b1", text: "hi" },
    });
    expect((await sent).result).toEqual({ requestId: "r1" });
    // Its saved thread_send goes on as it is: every computer takes it.
    const args = { botId: "b1", taskId: "t1", message: "hi", mode: "steer" };
    const thread = callTool(token, "thread_send", { ...args, computer: "desk" });
    expect(await answers(ws, { ok: true, result: { entryId: "e1" } })).toMatchObject({ tool: "thread_send", args });
    expect((await thread).result).toEqual({ entryId: "e1" });
    ws.ws.close();
  });

  it("renames the assistant itself through set_name", async () => {
    const user = "user_set_name";
    await owned(user, "desk");
    const token = await oauthToken(user, undefined, CLAUDE);
    expect((await callTool(token, "whoami")).result.address).toBe("claude");
    expect((await callTool(token, "set_name", { name: "Research Claude" })).result).toMatchObject({ address: "research-claude", shown: "research-claude@cloud" });
    expect((await callTool(token, "set_name", { name: "claude" })).error).toContain("is taken");
  });
});

describe("assistant addresses", () => {
  it("come from the client's domain, never its own name", () => {
    expect(domainOf(CHATGPT)).toBe("chatgpt.com");
    expect(domainOf("https://www.Example.org/c.json")).toBe("example.org");
    expect(domainOf("zUoJne5kBCDVpzHb")).toBeNull();
    expect(domainOf("http://evil.example/c.json")).toBeNull();
    expect(nameFor("chatgpt.com")).toEqual({ base: "chatgpt", label: "ChatGPT" });
    expect(nameFor("auth.openai.com")).toEqual({ base: "chatgpt", label: "ChatGPT" });
    expect(nameFor("claude.ai")).toEqual({ base: "claude", label: "Claude" });
    expect(nameFor("notchatgpt.com")).toEqual({ base: "notchatgpt", label: "notchatgpt.com" });
    expect(nameFor("chatgpt.example.dev")).toEqual({ base: "chatgpt", label: "chatgpt.example.dev" });
    expect(nameFor(null)).toEqual({ base: "assistant", label: "Cloud assistant" });
    expect(handle("  My GPT!! ")).toBe("my-gpt");
    expect(handle("!!!")).toBe("assistant");
  });

  it("are the account's: one per app, numbered on a clash, renamed and forgotten without reuse", async () => {
    const user = "user_names";
    const host = await owned(user, "desk");
    // The account's computers pull the new list at once.
    const ws = await hostSocket(host);
    const told = () => ws.nextT("cloud.changed");
    // A domain that only looks like a known app's never takes its bare name.
    const lookalike = "https://chatgpt.example.dev/client.json";
    expect((await callTool(await oauthToken(user, undefined, lookalike), "whoami")).result.address).toBe("chatgpt-2");
    await told();
    const gpt = await oauthToken(user, undefined, CHATGPT);
    expect((await callTool(gpt, "whoami")).result).toMatchObject({ address: "chatgpt", label: "ChatGPT", domain: "chatgpt.com", shown: "chatgpt@cloud", family: "chatgpt" });
    await told();
    // Every conversation of one app is the same assistant; a second app from the same domain gets a number.
    expect((await callTool(await oauthToken(user, undefined, CHATGPT), "whoami")).result.address).toBe("chatgpt");
    await ws.none((m) => m.t === "cloud.changed");
    const other = "https://chatgpt.com/oauth/def/client.json";
    expect((await callTool(await oauthToken(user, undefined, other), "whoami")).result.address).toBe("chatgpt-3");
    expect((await callTool(await oauthToken(user, undefined, CLAUDE), "whoami")).result.address).toBe("claude");
    await told();
    await told();
    // Another account names its own.
    expect((await callTool(await oauthToken("user_else", undefined, other), "whoami")).result.address).toBe("chatgpt");

    const state = async () => (await call("GET", "/v1/host/state", { key: host.sign })).body.assistants;
    expect((await state()).map((a: Json) => a.address)).toEqual(["chatgpt-2", "chatgpt", "chatgpt-3", "claude"]);

    const rename = (clientId: string, name: string) => call("POST", "/v1/host/assistants/rename", { key: host.sign, body: { clientId, name } });
    expect((await rename(other, "Work GPT")).body.assistant).toMatchObject({ address: "work-gpt", label: "ChatGPT" });
    await told();
    // A retired address never goes to another, nor one in use.
    expect((await rename(CLAUDE, "chatgpt-3")).status).toBe(409);
    expect((await rename(CLAUDE, "chatgpt")).status).toBe(409);
    expect((await rename(CLAUDE, "!!")).status).toBe(409);
    await ws.none((m) => m.t === "cloud.changed");
    expect((await call("POST", "/v1/host/assistants/forget", { key: host.sign, body: { clientId: CHATGPT } })).status).toBe(200);
    await told();
    expect((await state()).map((a: Json) => a.address)).toEqual(["chatgpt-2", "work-gpt", "claude"]);
    // Forgotten, its next call registers it again, under an address never given before.
    expect((await callTool(gpt, "whoami")).result.address).toBe("chatgpt-4");
    ws.ws.close();
  });

  it("go with a deleted account", async () => {
    const user = "user_deleted_assistants";
    await owned(user, "desk");
    expect((await callTool(await oauthToken(user, undefined, CHATGPT), "whoami")).result.address).toBe("chatgpt");
    expect((await deliverClerk(`msg_${crypto.randomUUID()}`, { type: "user.deleted", data: { id: user } })).status).toBe(200);
    const left = await env.DB.prepare("SELECT COUNT(*) AS n FROM assistant_clients WHERE owner_user_id = ?").bind(user).first<{ n: number }>();
    expect(left?.n).toBe(0);
    // A token from before the deletion still verifies, but registers nothing again.
    const again = await rpc(await oauthToken(user, undefined, CHATGPT), "tools/call", { name: "whoami", arguments: {} });
    expect(again.body.error?.code).toBe(-32001);
    expect((await env.DB.prepare("SELECT COUNT(*) AS n FROM assistant_clients WHERE owner_user_id = ?").bind(user).first<{ n: number }>())?.n).toBe(0);
  });

  it("retire every address two renames at once give up", async () => {
    const user = "user_racing_renames";
    await owned(user, "desk");
    await callTool(await oauthToken(user, undefined, CLAUDE), "whoami");
    const { rename } = await import("../src/assistant-clients");
    const [a, b] = await Promise.all([rename(env, user, CLAUDE, "middle"), rename(env, user, CLAUDE, "last")]);
    expect(a.ok && b.ok).toBe(true);
    const { results } = await env.DB.prepare("SELECT address FROM assistant_retired WHERE owner_user_id = ? ORDER BY address").bind(user).all<{ address: string }>();
    const now = (await env.DB.prepare("SELECT address FROM assistant_clients WHERE owner_user_id = ?").bind(user).first<{ address: string }>())?.address;
    // claude, and whichever of middle/last isn't the one it ended on.
    expect(results.map((r) => r.address)).toEqual(["claude", now === "last" ? "middle" : "last"].sort());
  });

  it("are refused to a computer outside an account", async () => {
    const host = await newHost();
    expect((await call("GET", "/v1/host/state", { key: host.sign })).body.assistants).toEqual([]);
    expect((await call("POST", "/v1/host/assistants/forget", { key: host.sign, body: { clientId: CHATGPT } })).status).toBe(403);
  });
});

describe("tasks (the Tasks extension)", () => {
  const TASKS = { "io.modelcontextprotocol/clientCapabilities": { extensions: { "io.modelcontextprotocol/tasks": {} } } };
  const HOST_TASK = "a".repeat(64);
  const working = { taskId: HOST_TASK, status: "working", createdAt: "2026-12-07T00:00:00.000Z", lastUpdatedAt: "2026-12-07T00:00:00.000Z", ttlMs: 604800000, pollIntervalMs: 10000 };

  it("answers a declaring client's work with a task named for its computer, and only a declaring one", async () => {
    const token = await oauthToken("user_tasks");
    const host = await owned("user_tasks", "desk");
    const ws = await hostSocket(host);
    const launch = rpc(token, "tools/call", { name: "thread_launch", arguments: { botId: "b", message: "go" }, _meta: TASKS });
    const call = await answers(ws, { ok: true, result: { ...working, resultType: "task", statusMessage: "Thread started" } });
    expect(call).toMatchObject({ tool: "thread_launch", tasks: true });
    const task = (await launch).body.result;
    expect(task).toMatchObject({ resultType: "task", status: "working", taskId: `${host.cid}.${HOST_TASK}` });

    const plain = callTool(token, "thread_launch", { botId: "b", message: "go" });
    expect(await answers(ws, { ok: true, result: { thread: { botId: "b", taskId: "t" } } })).toMatchObject({ tasks: false });
    expect((await plain).result).toEqual({ thread: { botId: "b", taskId: "t" } });

    const got = rpc(token, "tasks/get", { taskId: task.taskId, _meta: TASKS });
    const asked = await answers(ws, { ok: true, result: { ...working, status: "completed", result: { content: [{ type: "text", text: "{}" }], isError: false } } });
    expect(asked).toMatchObject({ tool: "tasks_get", args: { taskId: HOST_TASK } });
    expect((await got).body.result).toMatchObject({ resultType: "complete", status: "completed", taskId: task.taskId });

    const lost = rpc(token, "tasks/get", { taskId: task.taskId, _meta: TASKS });
    await answers(ws, { ok: false, error: "Task not found: no such task of yours here, or it expired (code: not_found)" });
    expect((await lost).body.error.code).toBe(-32602);
    const cancel = rpc(token, "tasks/cancel", { taskId: task.taskId, _meta: TASKS });
    expect(await answers(ws, { ok: true, result: {} })).toMatchObject({ tool: "tasks_cancel" });
    expect((await cancel).body.result).toEqual({ resultType: "complete", _meta: expect.any(Object) });

    // Not a task of this account's computers, or a client that didn't declare the extension.
    expect((await rpc(token, "tasks/get", { taskId: `other.${HOST_TASK}`, _meta: TASKS })).body.error.code).toBe(-32602);
    expect((await rpc(token, "tasks/get", { taskId: task.taskId })).body.error).toMatchObject({
      code: -32021,
      data: { requiredCapabilities: { extensions: { "io.modelcontextprotocol/tasks": {} } } },
    });
    expect((await rpc(token, "server/discover", {})).body.result.capabilities.extensions).toEqual({ "io.modelcontextprotocol/tasks": {} });
    ws.ws.close();
  });

  it("streams a task's changes as the host pushes them, and ends once it ended", async () => {
    const token = await oauthToken("user_listen");
    const host = await owned("user_listen", "desk");
    const ws = await hostSocket(host);
    const taskId = `${host.cid}.${HOST_TASK}`;
    const opening = SELF.fetch(`${ORIGIN}/mcp`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json, text/event-stream", Authorization: `Bearer ${token}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 77, method: "subscriptions/listen", params: { _meta: TASKS, notifications: { taskIds: [taskId, "nope"] } } }),
    });
    const call = await answers(ws, { ok: true, result: { tasks: [working], gone: [] } });
    expect(call).toMatchObject({ tool: "tasks_listen", args: { tasks: [HOST_TASK] } });
    const res = await opening;
    expect(res.headers.get("Content-Type")).toBe("text/event-stream");
    const events = sse(res.body!);
    const ack = await events.next();
    expect(ack).toMatchObject({ method: "notifications/subscriptions/acknowledged", params: { notifications: { taskIds: [taskId] }, _meta: { "io.modelcontextprotocol/subscriptionId": 77 } } });
    expect(await events.next()).toMatchObject({ method: "notifications/tasks", params: { taskId, status: "working" } });
    ws.send({ t: "assistant.task", sub: call.args.sub, task: { ...working, status: "completed", lastUpdatedAt: "2026-12-07T00:01:00.000Z", result: { content: [] } } });
    expect(await events.next()).toMatchObject({ method: "notifications/tasks", params: { taskId, status: "completed" } });
    expect(await events.next()).toMatchObject({ id: 77, result: { resultType: "complete" } });
    ws.ws.close();
  });

  it("passes a client's answers to its task's inputRequests on to the computer", async () => {
    const token = await oauthToken("user_task_update");
    const host = await owned("user_task_update", "desk");
    const ws = await hostSocket(host);
    const inputResponses = { card1: { action: "accept", content: { option: "Ship it" } } };
    const update = rpc(token, "tasks/update", { taskId: `${host.cid}.${HOST_TASK}`, inputResponses, _meta: TASKS });
    expect(await answers(ws, { ok: true, result: {} })).toMatchObject({ tool: "tasks_update", args: { taskId: HOST_TASK, inputResponses } });
    expect((await update).body.result).toMatchObject({ resultType: "complete" });
    ws.ws.close();
  });

  it("refuses a listen for tasks from a client that didn't declare the extension", async () => {
    const token = await oauthToken("user_listen_plain");
    const r = await rpc(token, "subscriptions/listen", { notifications: { taskIds: ["x"] } });
    expect(r.body.error.code).toBe(-32021);
  });
});

/** The JSON-RPC messages of an SSE stream, one at a time. */
function sse(body: ReadableStream<Uint8Array>) {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  return {
    async next(): Promise<Json> {
      for (;;) {
        const end = buffer.indexOf("\n\n");
        if (end >= 0) {
          const block = buffer.slice(0, end);
          buffer = buffer.slice(end + 2);
          const data = block.split("\n").find((l) => l.startsWith("data: "));
          if (data) return JSON.parse(data.slice(6));
          continue;
        }
        const { value, done } = await reader.read();
        if (done) throw new Error("the stream ended");
        buffer += decoder.decode(value, { stream: true });
      }
    },
  };
}

describe("host calls", () => {
  it("time out when the host never answers (an older host ignores them)", async () => {
    const sent: string[] = [];
    const calls = new HostCalls();
    const answer = await calls.ask({ send: (m: string) => sent.push(m) } as unknown as WebSocket, { t: "assistant.call" }, 20);
    expect(answer).toEqual({ ok: false, code: "timeout" });
    expect(JSON.parse(sent[0]!)).toMatchObject({ t: "assistant.call", id: expect.any(String) });
  });
});
