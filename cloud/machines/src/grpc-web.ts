// gRPC-Web (https://github.com/grpc/grpc/blob/master/doc/PROTOCOL-WEB.md), which boxd's API answers over plain HTTP,
// and the little protobuf its messages need: numbers, booleans, strings, bytes and messages inside messages. Every frame
// is a flags byte, its payload's big-endian length and the payload; the last one of an answer (flag 0x80) is the
// trailer, which says how the call went.

/** One field of a message: its number in the `.proto`, and its value (a message inside is its bytes). */
export type Field = readonly [number, string | number | boolean | Uint8Array];

/** A message as read: every value of each field number, in order; text and inner messages stay bytes. */
export type Fields = ReadonlyMap<number, readonly (number | Uint8Array)[]>;

/** What a call came to: its messages and its gRPC status. */
export interface GrpcAnswer {
  messages: Uint8Array[];
  /** 0 when it worked; null when the answer ended before saying, so nothing is known of how it went. */
  status: number | null;
  message: string;
}

const HEADER = 5;
const TRAILER = 0x80;

const VARINT = 0;
const FIXED64 = 1;
const BYTES = 2;
const FIXED32 = 5;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function concat(parts: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** A whole number from 0 up, seven bits a byte. Division, not shifts: a memory size passes 32 bits. */
function varint(n: number): Uint8Array {
  const out: number[] = [];
  for (; n >= 0x80; n = Math.floor(n / 0x80)) out.push((n % 0x80) | 0x80);
  return Uint8Array.from([...out, n]);
}

/** A protobuf message with these fields, each as given (`false` and 0 are sent too). */
export function message(...fields: Field[]): Uint8Array {
  return concat(
    fields.flatMap(([field, value]) => {
      if (typeof value === "number" || typeof value === "boolean") return [varint(field * 8 + VARINT), varint(Number(value))];
      const bytes = typeof value === "string" ? encoder.encode(value) : value;
      return [varint(field * 8 + BYTES), varint(bytes.length), bytes];
    }),
  );
}

/** Reads a protobuf message; null when the bytes aren't a whole one. */
export function readMessage(bytes: Uint8Array): Fields | null {
  const fields = new Map<number, (number | Uint8Array)[]>();
  let at = 0;
  // Read as 64 bits and then signed: a negative exit code takes ten bytes.
  const number = (): number | null => {
    let n = 0n;
    for (let shift = 0n; shift < 70n && at < bytes.length; shift += 7n) {
      const byte = bytes[at++]!;
      n |= BigInt(byte & 0x7f) << shift;
      if (byte < 0x80) return Number(BigInt.asIntN(64, n));
    }
    return null;
  };
  while (at < bytes.length) {
    const tag = number();
    if (tag === null) return null;
    const type = tag % 8;
    const value = type === VARINT || type === BYTES ? number() : type === FIXED64 ? 8 : type === FIXED32 ? 4 : null;
    if (value === null) return null;
    if (type === VARINT) {
      push(fields, (tag - type) / 8, value);
      continue;
    }
    if (value < 0 || at + value > bytes.length) return null;
    // No field Codync reads is of a fixed width: those are passed over.
    if (type === BYTES) push(fields, (tag - type) / 8, bytes.subarray(at, at + value));
    at += value;
  }
  return fields;
}

function push(fields: Map<number, (number | Uint8Array)[]>, field: number, value: number | Uint8Array) {
  const values = fields.get(field);
  if (values) values.push(value);
  else fields.set(field, [value]);
}

/** A text field, or "" when it isn't there. */
export function text(fields: Fields, field: number): string {
  const value = fields.get(field)?.at(-1);
  return value instanceof Uint8Array ? decoder.decode(value) : "";
}

/** The messages in a field, read; one that can't be read is left out. */
export const inner = (fields: Fields, field: number): Fields[] =>
  (fields.get(field) ?? []).map((v) => (v instanceof Uint8Array ? readMessage(v) : null)).filter((m) => m !== null);

/** A call's body: each message in a frame of its own. */
export const frames = (...messages: Uint8Array[]): Uint8Array<ArrayBuffer> => concat(messages.flatMap((m) => [frameHeader(0, m.length), m]));

function frameHeader(flags: number, length: number): Uint8Array {
  const out = new Uint8Array(HEADER);
  out[0] = flags;
  new DataView(out.buffer).setUint32(1, length);
  return out;
}

/** An answer's body as a server writes it: its messages, then the trailer with how the call went (for stand-ins). */
export function answerBody(status: number, note: string, ...messages: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const trailer = encoder.encode(`grpc-status: ${status}\r\ngrpc-message: ${encodeURIComponent(note)}\r\n`);
  return concat([frames(...messages), frameHeader(TRAILER, trailer.length), trailer]);
}

/** A status as it is written; anything but digits (nothing at all, where the answer was cut) says nothing. */
const statusOf = (raw: string | null | undefined) => (raw && /^\d+$/.test(raw) ? Number(raw) : null);

/** `grpc-message` is percent-encoded; one that isn't is shown as it came. */
function noteOf(raw: string | null | undefined): string {
  try {
    return decodeURIComponent(raw ?? "");
  } catch {
    return raw ?? "";
  }
}

/** Reads an answer. A call refused before any message has its status in the HTTP headers only. A frame that isn't all
 * there ends the reading, so an answer cut inside its trailer never passes for one that worked. */
export function grpcWebAnswer(body: Uint8Array, headers: { get(name: string): string | null }): GrpcAnswer {
  const answer: GrpcAnswer = { messages: [], status: statusOf(headers.get("grpc-status")), message: noteOf(headers.get("grpc-message")) };
  const view = new DataView(body.buffer, body.byteOffset, body.byteLength);
  let at = 0;
  while (at + HEADER <= body.length) {
    const end = at + HEADER + view.getUint32(at + 1);
    if (end > body.length) break;
    const payload = body.subarray(at + HEADER, end);
    if (body[at]! & TRAILER) {
      const trailer = new Map(
        decoder
          .decode(payload)
          .split("\r\n")
          .map((line) => [line.slice(0, line.indexOf(":")).trim().toLowerCase(), line.slice(line.indexOf(":") + 1).trim()]),
      );
      return { ...answer, status: statusOf(trailer.get("grpc-status")), message: noteOf(trailer.get("grpc-message")) };
    }
    answer.messages.push(payload);
    at = end;
  }
  return answer;
}
