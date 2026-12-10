// gRPC-Web (https://github.com/grpc/grpc/blob/master/doc/PROTOCOL-WEB.md), which boxd's API speaks over plain HTTP:
// each message is a flags byte, its big-endian length and its protobuf; the answer ends with a trailer frame (flag
// 0x80) that carries `grpc-status`, or carries it in its headers when it failed before any message. Only the protobuf
// wire types boxd's messages use here: varints, strings, bytes, nested messages and maps.

/** A protobuf message to write, by field number. `undefined`, `false`, `0` and `""` are left out (proto3's defaults); a
 * `Map` is a map field, a list a repeated one. */
export interface ProtoMessage {
  [field: number]: ProtoValue | ProtoValue[] | Map<string, string> | undefined;
}
type ProtoValue = string | number | boolean | Uint8Array | ProtoMessage;

/** A message as read: each field number's values in order, a varint as a number, anything length-delimited as bytes. */
export type ProtoFields = Map<number, (number | Uint8Array)[]>;

/** What the caller reads back from a gRPC-Web answer: its messages, and the call's status (0 when it worked). */
export interface GrpcAnswer {
  messages: Uint8Array[];
  status: number;
  message: string;
}

const TRAILER = 0x80;

/** The status of an answer that carried none (cut off before its trailer). */
export const NO_STATUS = -1;
const utf8 = new TextEncoder();

/** A memory size passes 2^32 and a negative number takes ten bytes, so it goes through a 64-bit BigInt. */
function varint(out: number[], n: number) {
  let v = BigInt.asUintN(64, BigInt(n));
  while (v >= 0x80n) {
    out.push(Number(v & 0x7fn) | 0x80);
    v >>= 7n;
  }
  out.push(Number(v));
}

function bytesField(out: number[], field: number, bytes: Uint8Array) {
  varint(out, field * 8 + 2);
  varint(out, bytes.length);
  for (const b of bytes) out.push(b);
}

function write(out: number[], field: number, v: ProtoValue) {
  if (typeof v === "number" || typeof v === "boolean") {
    if (!v) return;
    varint(out, field * 8);
    varint(out, Number(v));
  } else if (typeof v === "string") {
    if (v) bytesField(out, field, utf8.encode(v));
  } else if (v instanceof Uint8Array) {
    if (v.length) bytesField(out, field, v);
  } else {
    bytesField(out, field, encode(v));
  }
}

/** A message's protobuf bytes. */
export function encode(message: ProtoMessage): Uint8Array {
  const out: number[] = [];
  for (const [key, v] of Object.entries(message)) {
    const field = Number(key);
    if (v === undefined) continue;
    if (Array.isArray(v)) for (const item of v) write(out, field, item);
    else if (v instanceof Map) for (const [k, value] of v) write(out, field, { 1: k, 2: value });
    else write(out, field, v);
  }
  return Uint8Array.from(out);
}

/** A message's fields (unknown ones kept, fixed-width ones skipped). Throws on bytes that aren't protobuf. */
export function decode(bytes: Uint8Array): ProtoFields {
  const fields: ProtoFields = new Map();
  let i = 0;
  // A negative int32 or int64 is ten bytes, two's complement: read exactly, then signed.
  const read = () => {
    let n = 0n;
    for (let shift = 0n; ; shift += 7n) {
      if (i >= bytes.length || shift > 63n) throw new Error("truncated protobuf");
      const b = bytes[i++]!;
      n |= BigInt(b & 0x7f) << shift;
      if (b < 0x80) return Number(BigInt.asIntN(64, n));
    }
  };
  while (i < bytes.length) {
    const tag = read();
    const field = Math.floor(tag / 8);
    let value: number | Uint8Array;
    switch (tag % 8) {
      case 0:
        value = read();
        break;
      case 1:
        i += 8;
        if (i > bytes.length) throw new Error("truncated protobuf");
        continue;
      case 2: {
        const n = read();
        if (n < 0 || i + n > bytes.length) throw new Error("truncated protobuf");
        value = bytes.subarray(i, i + n);
        i += n;
        break;
      }
      case 5:
        i += 4;
        if (i > bytes.length) throw new Error("truncated protobuf");
        continue;
      default:
        throw new Error(`unsupported protobuf wire type ${tag % 8}`);
    }
    fields.set(field, [...(fields.get(field) ?? []), value]);
  }
  return fields;
}

const utf8Decoder = new TextDecoder();

/** A string field's last value, or `""`. */
export const text = (m: ProtoFields, field: number) => {
  const v = m.get(field)?.at(-1);
  return v instanceof Uint8Array ? utf8Decoder.decode(v) : "";
};

/** A varint field's last value, or 0. */
export const num = (m: ProtoFields, field: number) => {
  const v = m.get(field)?.at(-1);
  return typeof v === "number" ? v : 0;
};

/** A message field's values, read. */
export const messages = (m: ProtoFields, field: number) =>
  (m.get(field) ?? []).filter((v): v is Uint8Array => v instanceof Uint8Array).map(decode);

/** A request body: each message in its frame (flags 0). */
export function frames(...messages: ProtoMessage[]): Uint8Array<ArrayBuffer> {
  const parts = messages.map(encode);
  const out = new Uint8Array(parts.reduce((n, p) => n + 5 + p.length, 0));
  let at = 0;
  for (const p of parts) {
    new DataView(out.buffer).setUint32(at + 1, p.length);
    out.set(p, at + 5);
    at += 5 + p.length;
  }
  return out;
}

const percentDecoded = (raw: string) => {
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
};

/** An answer's messages and status, from its body and its headers (a call refused before any message has its status
 * only there). */
export function grpcWebAnswer(bytes: Uint8Array, headers: { get(name: string): string | null }): GrpcAnswer {
  const status = headers.get("grpc-status");
  const answer: GrpcAnswer = { messages: [], status: status === null ? NO_STATUS : Number(status), message: percentDecoded(headers.get("grpc-message") ?? "") };
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  for (let i = 0; i + 5 <= bytes.length; ) {
    const n = view.getUint32(i + 1);
    const payload = bytes.subarray(i + 5, i + 5 + n);
    if (bytes[i]! & TRAILER) {
      for (const line of utf8Decoder.decode(payload).split("\r\n")) {
        const at = line.indexOf(":");
        const key = line.slice(0, at).trim().toLowerCase();
        if (key === "grpc-status") answer.status = Number(line.slice(at + 1).trim());
        if (key === "grpc-message") answer.message = percentDecoded(line.slice(at + 1).trim());
      }
    } else answer.messages.push(payload);
    i += 5 + n;
  }
  return answer;
}
