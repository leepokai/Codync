// Connect's stream framing (https://connectrpc.com/docs/protocol#streaming-rpcs), which E2B's envd speaks: each
// message is a flags byte, its big-endian length and its JSON.

/** A Connect stream request: its one message, framed (flags 0). */
export function envelope(message: unknown): Uint8Array {
  const json = new TextEncoder().encode(JSON.stringify(message));
  const out = new Uint8Array(5 + json.length);
  new DataView(out.buffer).setUint32(1, json.length);
  out.set(json, 5);
  return out;
}

/** A Connect stream's body: its messages, in order (the end-of-stream frame's too). */
export function connectMessages(bytes: Uint8Array): unknown[] {
  const out: unknown[] = [];
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  for (let i = 0; i + 5 <= bytes.length; ) {
    const n = view.getUint32(i + 1);
    out.push(JSON.parse(new TextDecoder().decode(bytes.subarray(i + 5, i + 5 + n))));
    i += 5 + n;
  }
  return out;
}
