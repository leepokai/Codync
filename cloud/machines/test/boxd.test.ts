import { describe, expect, it } from "vitest";
import { answerBody, boxd, grpcWebAnswer, type HttpRequest, message, readMessage, text } from "../src";
import { frames, inner } from "../src/grpc-web";

const ID = "55bf0c40-07b6-4511-84b1-50d56572b483";
const none = new Headers();

/** The messages a request carries (a request is framed as an answer is). */
const sent = (r: HttpRequest) => grpcWebAnswer(r.raw!, none).messages.map((m) => readMessage(m)!);
const answer = (status: number, note = "", ...messages: Uint8Array[]) => ({ status: 200, body: grpcWebAnswer(answerBody(status, note, ...messages), none) });
const vm = (state: string, name = "codync-a1b2") => message([1, ID], [2, name], [5, state], [17, 1_798_207_602]);

describe("boxd", () => {
  it("creates an isolated machine of the size asked, under a name boxd takes once", () => {
    const r = boxd.create({ name: "codync-User_AB12", size: "small", files: [], setupScript: "true" }, "clm_1");
    expect(r).toMatchObject({ method: "POST", path: "/boxd.api.v1.BoxdApi/CreateVm", headers: { "content-type": "application/grpc-web+proto" } });
    const [spec] = sent(r);
    expect(text(spec!, 1)).toBe("codync-user_ab12");
    expect(inner(spec!, 8)[0]).toEqual(new Map([[1, [2]], [2, [8 * 2 ** 30]]]));
    expect(spec!.get(12)).toEqual([1]);
    expect([1, 2].map((f) => text(inner(spec!, 14)[0]!, f))).toEqual(["codync", "cloud"]);
    expect(boxd.keyPattern.test(`bxd_${"a1".repeat(21)}Z`)).toBe(true);
    expect(boxd.keyPattern.test("bxd_short")).toBe(false);
  });

  it("names the machine in each call, and says which calls only read", () => {
    const calls = { GetVm: boxd.get(ID), HibernateVm: boxd.sleep(ID, "k"), WakeVm: boxd.wake(ID, "k"), DestroyVm: boxd.destroy(ID, "k"), SetProxyAuth: boxd.protect!(ID) };
    for (const [rpc, r] of Object.entries(calls)) {
      expect(r.path).toBe(`/boxd.api.v1.BoxdApi/${rpc}`);
      expect(text(sent(r)[0]!, 1)).toBe(ID);
      expect(r.reads).toBe(rpc === "GetVm" ? true : undefined);
    }
    // The proxy without a name, which is the machine's own address.
    expect(sent(calls.SetProxyAuth)[0]!.has(2)).toBe(false);
    expect(text(sent(calls.SetProxyAuth)[0]!, 3)).toBe("on");
  });

  it("reads machines in every state, a create's answer and a hibernate's empty one", () => {
    const states = { pending: "starting", running: "running", suspended: "running", hibernated: "stopped", stopped: "stopped", failed: "failed", destroyed: "deleted" };
    for (const [theirs, ours] of Object.entries(states)) {
      expect(boxd.machine(answer(0, "", vm(theirs)))).toEqual({ ok: true, value: { provider: "boxd", id: ID, state: ours } });
    }
    expect(boxd.machine(answer(0, "", message([1, ID], [2, "n"], [6, "running"])))).toEqual({ ok: true, value: { provider: "boxd", id: ID, state: "running" } });
    expect(boxd.machine(answer(0, "", message([1, ID], [9, vm("starting")])))).toMatchObject({ value: { id: ID, state: "starting" } });
    expect(boxd.machine(answer(0, "", new Uint8Array()))).toEqual({ ok: true, value: { provider: "boxd", id: "", state: "starting" } });
    expect(boxd.machine(answer(0, "", vm("melting")))).toMatchObject({ ok: false, code: "badResponse", retryable: true });
    expect(boxd.machine(answer(0))).toMatchObject({ ok: false, code: "badResponse" });
  });

  it("reads each refusal, though all of them come with HTTP 200", () => {
    const refusals = [
      [16, "API key not recognized: it was deleted, or it is not a key of this cluster", "keyRejected"],
      [16, "API key expired", "keyExpired"],
      [7, "permission denied", "keyMissingAction"],
      [5, "VM not found (region fra)", "notFound"],
      [9, "name 'codync-a1b2' is already taken", "refused"],
      [9, "Add a payment method to create a machine", "planRequired"],
      [8, "You already have 2 machines, the most without a payment method.", "machineLimit"],
      [8, "You ran out of credits", "planRequired"],
      [8, "rate limit exceeded", "busy"],
      [9, "the machine is migrating", "busy"],
      [14, "no host", "unavailable"],
      [3, "bad name", "refused"],
    ] as const;
    for (const [status, note, code] of refusals) expect(boxd.machine(answer(status, note)), note).toMatchObject({ ok: false, code, detail: `grpc${status}`, message: note });
    expect(boxd.deleted(answer(5, "VM not found"))).toEqual({ ok: true, value: null });
    expect(boxd.deleted(answer(14, "down"))).toMatchObject({ ok: false, code: "unavailable" });
    // Something in front of the API answered instead.
    expect(boxd.done({ status: 502, body: null })).toMatchObject({ code: "unavailable", retryable: true });
    expect(boxd.done({ status: 401, body: null })).toMatchObject({ code: "keyRejected", needsOwner: true });
    expect(boxd.done({ status: 200, body: { hello: 1 } })).toMatchObject({ code: "badResponse" });
  });

  it("never takes a cut-off answer for one that worked, wherever it was cut", () => {
    const whole = answerBody(0, "", vm("running"));
    for (let end = 0; end < whole.length; end++) {
      expect(boxd.done({ status: 200, body: grpcWebAnswer(whole.subarray(0, end), none) }), `cut at ${end}`).toMatchObject({ ok: false, code: "unavailable", retryable: true });
    }
    expect(boxd.done({ status: 200, body: grpcWebAnswer(whole, none) })).toEqual({ ok: true, value: null });
    // A trailer whose status is missing or empty says no more than none.
    for (const line of ["grpc-message: ok\r\n", "grpc-status:\r\n", "grpc-status: \r\n"]) {
      const bytes = new TextEncoder().encode(line);
      const body = new Uint8Array([0x80, 0, 0, 0, bytes.length, ...bytes]);
      expect(grpcWebAnswer(body, none).status).toBeNull();
    }
  });

  it("sets a machine up with one command, which worked only when it exited 0", () => {
    const r = boxd.setup!({ provider: "boxd", id: ID, state: "running" }, { files: [{ path: ".codync/managed.json", content: "{}" }], setupScript: "echo hi\n" });
    expect(r.path).toBe("/boxd.api.v1.BoxdApi/Exec");
    const [command, input] = sent(r);
    // In the machine's own mount namespace, back as the same user.
    expect([text(command!, 4), text(command!, 5)]).toEqual(['sudo -n nsenter --target 1 --mount sudo -n -H -u "$(id -un)" bash -s', ID]);
    expect(text(input!, 1)).toContain("setsid nohup bash .codync-setup.sh");
    expect(input!.get(2)).toEqual([1]);
    expect(boxd.done(answer(0, "", message([1, "out"]), message([6, 0])))).toEqual({ ok: true, value: null });
    expect(boxd.done(answer(0, "", message([1, "out"]), message([6, 3])))).toMatchObject({ ok: false, detail: "exit3", retryable: true });
  });

  it("lists the organization's machines, the deleted ones left out", () => {
    const listed = answer(0, "", message([1, vm("running", "build")], [1, vm("hibernated", "")], [1, vm("destroyed")]));
    expect(boxd.list!.read(listed)).toEqual({ ok: true, value: [{ id: ID, name: "build", state: "running" }, { id: ID, name: ID, state: "stopped" }] });
    expect(boxd.list!.read(answer(0, "", new Uint8Array()))).toEqual({ ok: true, value: [] });
    expect(boxd.list!.read(answer(16, "no"))).toMatchObject({ code: "keyRejected" });
  });
});

describe("gRPC-Web", () => {
  it("carries large numbers, negative ones, and passes over fields of a fixed width", () => {
    expect(readMessage(message([2, 32 * 2 ** 30]))!.get(2)).toEqual([32 * 2 ** 30]);
    const minusOne = Uint8Array.from([0x30, ...Array(9).fill(0xff), 0x01]);
    expect(readMessage(minusOne)!.get(6)).toEqual([-1]);
    const fixed = Uint8Array.from([0x09, 1, 2, 3, 4, 5, 6, 7, 8, 0x15, 1, 2, 3, 4, ...message([3, "x"])]);
    expect(text(readMessage(fixed)!, 3)).toBe("x");
    expect(readMessage(message([1, "abc"]).subarray(0, 3))).toBeNull();
  });

  it("reads a refusal sent in the headers alone, and a percent-encoded message", () => {
    expect(grpcWebAnswer(new Uint8Array(), new Headers({ "grpc-status": "16", "grpc-message": "no%20key" }))).toEqual({ messages: [], status: 16, message: "no key" });
    expect(grpcWebAnswer(answerBody(5, "machine “a” isn't there"), none).message).toBe("machine “a” isn't there");
    expect(grpcWebAnswer(frames(message([1, "a"])), none)).toMatchObject({ messages: [expect.any(Uint8Array)], status: null });
  });
});
