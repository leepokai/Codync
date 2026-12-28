import { describe, expect, it } from "vitest";
import { e2b } from "../src";
import { connectMessages } from "../src/connect";

const ID = "ixesvu4si88q3cys5jduz";

describe("e2b", () => {
  it("creates a sandbox that pauses at its timeout, named in its metadata", () => {
    expect(e2b.create({ name: "codync-User_AB12", size: "small", group: "codync", files: [], setupScript: "true" }, "clm_4fBfGLVSF1hFUKMA4Pjh7A")).toEqual({
      method: "POST",
      path: "/v2/sandboxes",
      // E2B refuses any key but `[a-z0-9-]`.
      headers: { "Idempotency-Key": "clm-4fbfglvsf1hfukma4pjh7a" },
      body: { templateID: "base", timeout: 3600, autoPause: true, metadata: { codync: "cloud", name: "codync-user_ab12" } },
    });
    expect(e2b.sleep(ID, "k")).toEqual({ method: "POST", path: `/sandboxes/${ID}/pause` });
    expect(e2b.wake(ID, "k")).toEqual({ method: "POST", path: `/v2/sandboxes/${ID}/connect`, body: { timeout: 3600 } });
    expect(e2b.destroy(ID, "k")).toEqual({ method: "DELETE", path: `/sandboxes/${ID}` });
    expect(e2b.keepAwake!(ID)).toEqual({ method: "POST", path: `/sandboxes/${ID}/timeout`, body: { timeout: 3600 } });
    expect(e2b.keyHeader).toBe("X-API-Key");
    expect(e2b.keyPattern.test(`e2b_${"0a".repeat(20)}`)).toBe(true);
    expect(e2b.keyPattern.test("e2b_short")).toBe(false);
    expect(e2b.checkAdmin({ status: 200, body: [] })).toBeNull();
  });

  it("reads sandboxes, a pause's empty answer and one already paused", () => {
    expect(e2b.machine({ status: 201, body: { sandboxID: ID, envdAccessToken: "tok" } })).toEqual({ ok: true, value: { provider: "e2b", id: ID, state: "running", access: "tok" } });
    expect(e2b.machine({ status: 200, body: { sandboxID: ID, state: "paused" } })).toMatchObject({ value: { state: "stopped" } });
    expect(e2b.machine({ status: 204, body: null })).toMatchObject({ ok: true, value: { state: "stopping" } });
    expect(e2b.machine({ status: 409, body: { code: 409, message: `Error pausing sandbox - sandbox '${ID}' is already paused` } })).toMatchObject({ value: { state: "stopped" } });
    expect(e2b.machine({ status: 401, body: { code: 401, message: "Invalid API key" } })).toMatchObject({ code: "keyRejected", needsOwner: true });
    expect(e2b.machine({ status: 404, body: { message: "doesn't exist" } })).toMatchObject({ code: "notFound", needsOwner: false });
    expect(e2b.machine({ status: 429, body: { message: "limit" } })).toMatchObject({ code: "busy", retryable: true });
    expect(e2b.machine({ status: 503, body: null })).toMatchObject({ code: "unavailable", retryable: true });
    expect(e2b.machine({ status: 200, body: {} })).toMatchObject({ code: "badResponse" });
    expect(e2b.deleted({ status: 404, body: null })).toEqual({ ok: true, value: null });
  });

  it("lists the project's sandboxes by the names Codync gave them", () => {
    expect(e2b.list!.request()).toEqual({ method: "GET", path: "/v2/sandboxes?state=running,paused&limit=100" });
    const read = e2b.list!.read({ status: 200, body: [
      { sandboxID: "a", state: "running", metadata: { name: "build" } },
      { sandboxID: "b", state: "paused", metadata: {} },
      { sandboxID: "c", state: "killed" },
    ] });
    expect(read).toEqual({ ok: true, value: [{ id: "a", name: "build", state: "running" }, { id: "b", name: "b", state: "stopped" }] });
  });

  it("sets a sandbox up through its envd with its own token, never the key", () => {
    const r = e2b.setup!({ provider: "e2b", id: ID, state: "running", access: "tok" }, { files: [], setupScript: "echo hi\n" });
    expect(r.url).toBe(`https://49983-${ID}.e2b.app/process.Process/Start`);
    expect(r.headers).toMatchObject({ "content-type": "application/connect+json", "x-access-token": "tok", authorization: `Basic ${btoa("user:")}` });
    const [message] = connectMessages(r.raw!) as [{ process: { cmd: string; args: string[] } }];
    expect(message.process.cmd).toBe("/bin/bash");
    expect(message.process.args[0]).toBe("-c");
    expect(message.process.args[1]).toContain("setsid nohup bash .codync-setup.sh");
    // The stream's end says how the command went.
    expect(e2b.done({ status: 200, body: [{ event: { start: { pid: 1 } } }, { event: { end: { exited: true } } }, {}] })).toEqual({ ok: true, value: null });
    expect(e2b.done({ status: 200, body: [{ event: { end: { exitCode: 2 } } }] })).toMatchObject({ ok: false, detail: "exit2" });
    expect(e2b.done({ status: 200, body: [{ error: { code: "unauthenticated", message: "bad token" } }] })).toMatchObject({ ok: false, detail: "unauthenticated" });
  });
});
