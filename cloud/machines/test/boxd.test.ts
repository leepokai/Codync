import { describe, expect, it } from "vitest";
import { boxd, grpcWebAnswer, type HttpResponse } from "../src";
import { decode, encode, messages, num, type ProtoMessage, text } from "../src/grpc-web";

const ID = "vm-test-0001";

/** A gRPC-Web answer as the caller reads it: these messages, and the call's status. */
const answer = (status: number, message: string, ...msgs: ProtoMessage[]): HttpResponse => ({
  status: 200,
  body: { messages: msgs.map(encode), status, message },
});
const reply = (...msgs: ProtoMessage[]) => answer(0, "", ...msgs);

/** The messages a request sends, read back from its frames. */
function sent(raw: Uint8Array | undefined) {
  return grpcWebAnswer(raw!, new Headers()).messages.map(decode);
}

describe("boxd", () => {
  it("creates an isolated machine with Codync's label, sized as asked", () => {
    const r = boxd.create({ name: "codync-User_AB12", size: "small", group: "codync", files: [], setupScript: "true", autoStopSeconds: 600 }, "clm_1");
    expect(r).toMatchObject({
      method: "POST",
      path: "/boxd.api.v1.BoxdApi/CreateVm",
      headers: { "content-type": "application/grpc-web+proto", "x-grpc-web": "1" },
    });
    const [m] = sent(r.raw);
    expect(text(m!, 1)).toBe("codync-user_ab12");
    expect(num(m!, 12)).toBe(1);
    const [config] = messages(m!, 8);
    expect([num(config!, 1), num(config!, 2)]).toEqual([2, 8 * 2 ** 30]);
    expect(messages(m!, 14).map((e) => [text(e, 1), text(e, 2)])).toEqual([["codync", "cloud"]]);
    expect(num(messages(sent(boxd.create({ name: "x", size: "medium", files: [], setupScript: "" }, "k").raw)[0]!, 8)[0]!, 2)).toBe(16 * 2 ** 30);
    expect(boxd.setsUpAtCreate).toBeUndefined();
    expect(boxd.backup).toBeUndefined();
    expect(boxd.deleteHistory).toBeUndefined();
    expect(boxd.keepAwake).toBeUndefined();
    expect(boxd.keyHeader).toBeUndefined();
  });

  it("sleeps as a hibernate and wakes, by id", () => {
    for (const [req, rpc] of [
      [boxd.get(ID), "GetVm"],
      [boxd.sleep(ID, "k1"), "HibernateVm"],
      [boxd.wake(ID, "k2"), "WakeVm"],
      [boxd.destroy(ID, "k3"), "DestroyVm"],
    ] as const) {
      expect(req.path).toBe(`/boxd.api.v1.BoxdApi/${rpc}`);
      expect(text(sent(req.raw)[0]!, 1)).toBe(ID);
    }
  });

  it("takes only keys shaped like boxd's", () => {
    expect(boxd.keyPattern.test(`bxd_${"aZ9".repeat(14)}x`)).toBe(true);
    expect(boxd.keyPattern.test(`bxd_${"a".repeat(42)}`)).toBe(false);
    expect(boxd.keyPattern.test(`ibk_${"a".repeat(43)}`)).toBe(false);
  });

  it("reads machines, a create's answer and the empty answer of a hibernate or a wake", () => {
    const vm = (status: string) => reply({ 1: ID, 2: "codync-u1", 5: status, 6: "always", 9: 2222 });
    expect(boxd.machine(vm("running"))).toEqual({ ok: true, value: { provider: "boxd", id: ID, state: "running" } });
    expect(boxd.machine(vm("pending"))).toMatchObject({ value: { state: "starting" } });
    expect(boxd.machine(vm("migrating"))).toMatchObject({ value: { state: "starting" } });
    // Standby wakes on the first packet; a hibernate passes through it for about a second.
    expect(boxd.machine(vm("suspended"))).toMatchObject({ value: { state: "running" } });
    expect(boxd.machine(vm("hibernated"))).toMatchObject({ value: { state: "stopped" } });
    expect(boxd.machine(vm("stopped"))).toMatchObject({ value: { state: "stopped" } });
    expect(boxd.machine(vm("failed"))).toMatchObject({ value: { state: "failed" } });
    expect(boxd.machine(vm("reticulating"))).toMatchObject({ ok: false, code: "badResponse" });
    // CreateVm: id (1), name (2), image (5), status (6), and the machine itself (9).
    expect(boxd.machine(reply({ 1: ID, 2: "codync-u1", 5: "ubuntu", 6: "running", 9: { 1: ID, 2: "codync-u1", 5: "starting" } }))).toEqual({
      ok: true,
      value: { provider: "boxd", id: ID, state: "starting" },
    });
    expect(boxd.machine(reply({ 1: ID, 2: "codync-u1", 5: "ubuntu", 6: "running" }))).toMatchObject({ value: { id: ID, state: "running" } });
    expect(boxd.machine(reply({}))).toEqual({ ok: true, value: { provider: "boxd", id: "", state: "starting" } });
    expect(boxd.machine(answer(0, ""))).toMatchObject({ ok: false, code: "badResponse" });
    expect(boxd.machine({ status: 200, body: null })).toMatchObject({ ok: false, code: "badResponse" });
  });

  it("maps boxd's errors into Codync's words", () => {
    const err = (status: number, message = "no") => boxd.machine(answer(status, message));
    expect(err(16, "API key not recognized: it was deleted, or it is not a key of this cluster")).toMatchObject({ code: "keyRejected", needsOwner: true, detail: "grpc16" });
    expect(err(16, "API key expired")).toMatchObject({ code: "keyExpired", needsOwner: true });
    expect(err(7)).toMatchObject({ code: "keyMissingAction", needsOwner: true });
    expect(err(5, "VM not found (region fra)")).toMatchObject({ code: "notFound", needsOwner: false, message: "VM not found (region fra)" });
    expect(err(8, "machine limit reached")).toMatchObject({ code: "machineLimit", needsOwner: true, retryable: false });
    expect(err(8, "rate limited")).toMatchObject({ code: "busy", needsOwner: false, retryable: true });
    expect(err(9)).toMatchObject({ code: "busy", retryable: true });
    // boxd's answer to a second create with the same name (checked live).
    expect(err(9, "name 'codync-u1' is already taken")).toMatchObject({ code: "refused", retryable: false, needsOwner: false });
    expect(err(14)).toMatchObject({ code: "unavailable", retryable: true });
    expect(err(13)).toMatchObject({ code: "unavailable", retryable: true });
    expect(err(3)).toMatchObject({ code: "refused", retryable: false, needsOwner: false });
    // No gRPC answer at all: a proxy in front, or the caller without a key.
    expect(boxd.machine({ status: 401, body: null })).toMatchObject({ code: "keyRejected", detail: "http401", needsOwner: true });
    expect(boxd.machine({ status: 502, body: null })).toMatchObject({ code: "unavailable", retryable: true });
    expect(boxd.deleted(answer(5, "VM not found"))).toEqual({ ok: true, value: null });
    expect(boxd.deleted(reply({}))).toEqual({ ok: true, value: null });
    expect(boxd.deleted(answer(16, "no"))).toMatchObject({ ok: false, code: "keyRejected" });
  });

  it("counts an exec only when its command exited 0, and any other answer that worked", () => {
    expect(boxd.done(reply({ 1: new TextEncoder().encode("hi\n") }, {}))).toEqual({ ok: true, value: null });
    expect(boxd.done(reply({ 1: new TextEncoder().encode("oops"), 10: true }, { 6: 3 }))).toMatchObject({ ok: false, code: "refused", detail: "exit3" });
    expect(boxd.done(reply({ 6: -1 }))).toMatchObject({ ok: false, detail: "exit-1" });
    // A machine (its field 6 is a string) or an empty answer is no exec.
    expect(boxd.done(reply({ 1: ID, 5: "running", 6: "always" }))).toEqual({ ok: true, value: null });
    expect(boxd.done(reply({}))).toEqual({ ok: true, value: null });
    expect(boxd.done(answer(16, "no"))).toMatchObject({ ok: false, code: "keyRejected", needsOwner: true });
  });

  it("sets a running machine up with one exec that writes the files and runs the script as a systemd unit", () => {
    const setup = { files: [{ path: ".codync/managed.json", content: '{"claimId":"clm_1","note":"it\'s ü"}' }], setupScript: "echo set up > done.txt\n" };
    const r = boxd.setup!({ provider: "boxd", id: ID, state: "running" }, setup);
    expect(r.path).toBe("/boxd.api.v1.BoxdApi/Exec");
    const [start, stdin, ...rest] = sent(r.raw);
    expect([text(start!, 4), text(start!, 5)]).toEqual(["bash -s", ID]);
    expect(num(stdin!, 2)).toBe(1);
    expect(rest).toEqual([]);
    const script = text(stdin!, 1);
    // Each file and both scripts go in as base64, decoded where they belong.
    const decoded = (target: string) => {
      const m = new RegExp(`printf %s '([A-Za-z0-9+/=]+)' \\| base64 -d > '?${target.replaceAll(".", "\\.")}'?\n`).exec(script);
      return m && new TextDecoder().decode(Uint8Array.from(atob(m[1]!), (ch) => ch.charCodeAt(0)));
    };
    expect(decoded(".codync/managed.json")).toBe(setup.files[0]!.content);
    expect(decoded(".codync-boxd-setup.sh")).toBe(setup.setupScript);
    // What the exec starts detached only hands the script to systemd, as `boxd`, logging where Codync looks.
    const unit = decoded(".codync-setup.sh")!;
    expect(unit).toMatch(/^exec sudo -n systemd-run --quiet --collect --unit="codync-setup-\$\(date \+%s\)" --uid="\$\(id -u\)" --gid="\$\(id -g\)" /);
    expect(unit).toContain('-p StandardOutput=append:"$HOME/.codync-setup.log" -p StandardError=append:"$HOME/.codync-setup.log"');
    expect(unit).toMatch(/ \/bin\/bash "\$HOME\/\.codync-boxd-setup\.sh"$/);
    expect(script).toMatch(/\nsetsid nohup bash \.codync-setup\.sh > \.codync-setup\.log 2>&1 < \/dev\/null &\n$/);
  });

  it("sends a setup over 1 MiB as several stdin messages (one message holds at most 4 MiB)", () => {
    const setup = { files: [{ path: "big.txt", content: "x".repeat(5 * 2 ** 20) }], setupScript: "true\n" };
    const [start, ...chunks] = sent(boxd.setup!({ provider: "boxd", id: ID, state: "running" }, setup).raw);
    expect(text(start!, 4)).toBe("bash -s");
    expect(chunks.length).toBeGreaterThan(5);
    expect(chunks.every((c) => num(c, 2) === 1 && (c.get(1)![0] as Uint8Array).length <= 2 ** 20)).toBe(true);
    const script = chunks.map((c) => text(c, 1)).join("");
    expect(script).toMatch(/^set -eu\numask 077\ncd ~\n/);
    expect(script).toContain(`printf %s '${btoa(setup.files[0]!.content)}' | base64 -d > 'big.txt'\n`);
  });

  it("lists the org's machines, without deleted ones", () => {
    expect(boxd.list!.request().path).toBe("/boxd.api.v1.BoxdApi/ListVms");
    const read = boxd.list!.read(
      reply({
        1: [
          { 1: "m_1", 2: "codync-cloud-test", 5: "hibernated" },
          { 1: "m_2", 2: "", 5: "running" },
          { 1: "m_3", 2: "gone", 5: "destroyed" },
        ],
        2: "ssh-ed25519 AAAA",
      }),
    );
    expect(read).toEqual({
      ok: true,
      value: [
        { id: "m_1", name: "codync-cloud-test", state: "stopped" },
        { id: "m_2", name: "m_2", state: "running" },
      ],
    });
    expect(boxd.list!.read(answer(16, "no"))).toMatchObject({ ok: false, code: "keyRejected" });
  });

  it("marks its reads, which are POSTs like every gRPC call", () => {
    expect([boxd.get(ID).read, boxd.list!.request().read, boxd.checkKey().read]).toEqual([true, true, true]);
    const writes = [boxd.create({ name: "x", size: "small", files: [], setupScript: "" }, "k"), boxd.sleep(ID, "k"), boxd.wake(ID, "k"), boxd.destroy(ID, "k")];
    expect(writes.map((w) => w.read)).toEqual([undefined, undefined, undefined, undefined]);
  });

  it("reads an answer cut off before its status as unavailable, not as done", () => {
    const cut = { status: 200, body: grpcWebAnswer(new Uint8Array(), new Headers()) };
    expect(boxd.done(cut)).toMatchObject({ ok: false, code: "unavailable", retryable: true });
    expect(boxd.machine(cut)).toMatchObject({ ok: false, code: "unavailable", retryable: true });
  });

  it("checks a key by asking who it belongs to; a key can't run the account", () => {
    expect(boxd.checkKey().path).toBe("/boxd.api.v1.BoxdApi/Whoami");
    expect(boxd.checkAdmin(reply({ 1: "usr_1" }))).toBeNull();
    expect(boxd.isAdmin(reply({}))).toBeNull();
  });
});

describe("grpc-web", () => {
  const frame = (flag: number, payload: Uint8Array) => {
    const out = new Uint8Array(5 + payload.length);
    out[0] = flag;
    new DataView(out.buffer).setUint32(1, payload.length);
    out.set(payload, 5);
    return out;
  };
  const join = (...parts: Uint8Array[]) => Uint8Array.from(parts.flatMap((p) => [...p]));

  it("reads an answer's messages and the status in its trailer frame", () => {
    const body = join(frame(0, encode({ 1: "a" })), frame(0, encode({ 6: 2 })), frame(0x80, new TextEncoder().encode("grpc-status: 9\r\ngrpc-message: still%20stopping\r\n")));
    const a = grpcWebAnswer(body, new Headers({ "content-type": "application/grpc-web+proto" }));
    expect(a.status).toBe(9);
    expect(a.message).toBe("still stopping");
    expect(a.messages.map(decode).map((m) => [text(m, 1), num(m, 6)])).toEqual([["a", 0], ["", 2]]);
  });

  it("reads a refusal that came only in the headers", () => {
    const a = grpcWebAnswer(new Uint8Array(), new Headers({ "grpc-status": "16", "grpc-message": "invalid%20authorization%20format" }));
    expect(a).toEqual({ messages: [], status: 16, message: "invalid authorization format" });
  });

  it("writes varints past 32 bits and reads negative ones back exactly", () => {
    expect(num(decode(encode({ 2: 16 * 2 ** 30 })), 2)).toBe(16 * 2 ** 30);
    // int32 -1 on the wire: ten bytes, two's complement.
    expect(num(decode(Uint8Array.from([0x30, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01])), 6)).toBe(-1);
    expect(() => decode(Uint8Array.from([0x0a, 0x05, 0x61]))).toThrow("truncated");
  });

  it("writes the same bytes as the encoder generated from boxd's api.proto", () => {
    const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
    // From the published SDK's generated code (`CreateVmRequest.encode`, `ExecChunk.encode`), 2026-12-10.
    const [create] = grpcWebAnswer(boxd.create({ name: "codync-u1", size: "small", files: [], setupScript: "" }, "k").raw!, new Headers()).messages;
    expect(hex(create!)).toBe("0a09636f64796e632d7531420808021080808080206001720f0a06636f64796e631205636c6f7564");
    const [start] = grpcWebAnswer(boxd.setup!({ provider: "boxd", id: "m1", state: "running" }, { files: [], setupScript: "" }).raw!, new Headers()).messages;
    expect(hex(start!)).toBe("220762617368202d732a026d31");
    expect(hex(encode({ 1: new TextEncoder().encode("hi"), 2: true, 6: -1 }))).toBe("0a026869100130ffffffffffffffffff01");
  });

  it("refuses a length that would read backwards or past the end", () => {
    expect(() => decode(Uint8Array.from([0x0a, 0xf5, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]))).toThrow("truncated");
    expect(() => decode(Uint8Array.from([0x09, 0x01]))).toThrow("truncated");
  });

  it("leaves proto3's defaults out, writes maps as entries and nested messages as messages", () => {
    expect(encode({ 1: "", 2: 0, 3: false, 4: undefined, 5: new Uint8Array() })).toEqual(new Uint8Array());
    const m = decode(encode({ 14: new Map([["k", "v"], ["a", "b"]]) }));
    expect(messages(m, 14).map((e) => `${text(e, 1)}=${text(e, 2)}`)).toEqual(["k=v", "a=b"]);
    const nested = messages(decode(encode({ 9: { 1: "id", 5: "running" } })), 9);
    expect(nested.map((n) => [text(n, 1), text(n, 5)])).toEqual([["id", "running"]]);
  });
});
