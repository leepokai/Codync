---
description: Read before you build the web client's crypto, sign-in, device key or content security policy.
---

# Web client: keys, sign-in and the page's own safety

A part of [the web client](../web-client.md). Proposed, nothing built. A § is a section of the [remote relay](../../reference/remote-relay.md) reference.

## Contents

- [End-to-end crypto](#end-to-end-crypto)
- [Pairing, sign-in and the device key](#pairing-sign-in-and-the-device-key)

## End-to-end crypto

`crypto.ts` uses `node:crypto` for SHA-256, HKDF, Ed25519 and random bytes, `Buffer` for bytes, and already uses
`@noble/ciphers` (ChaCha20-Poly1305) and `@noble/post-quantum` (X-Wing), both plain JS that run in a browser.
Feasible, with one shared file:

- Bytes become `Uint8Array`; base64url through a small helper (no `Buffer`).
- SHA-256 and HKDF from `@noble/hashes` (synchronous, same family as the libraries already used; WebCrypto's are async
  and would ripple through `FrameCodec`).
- Random bytes from `crypto.getRandomValues` (global in Node 20+ and every browser).
- Ed25519 **signing** goes behind a `Signer` (`{ pub: Uint8Array; sign(bytes): Promise<Uint8Array> }`): Node's
  `KeyObject` in the main process, a WebCrypto `Ed25519` `CryptoKey` in the browser, so the private key is
  non-extractable. `deviceHello` becomes async. Verifying the computer's `welcome.sig` uses `@noble/curves` `ed25519`
  (sync, public key only).
- Checked against `docs/reference/fixtures/remote-relay-vectors.json` in `node --test`, as today, plus one Playwright
  check that the browser build completes a handshake against a local cloud and host.

WebCrypto Ed25519 is in current Chrome, Safari and Firefox (the versions are checked against MDN when building); a
browser without it gets a "use a newer browser" page rather than a fallback key it could export.

## Pairing, sign-in and the device key

- **Signed in only.** Pairing over the relay without an account is refused today (§4.1 step 4), and the browser has
  no other route, so the web client starts at sign-in. Clerk accepts the app's origin as an authorized party
  (`CLERK_AUTHORIZED_PARTIES`).
- **One device per browser profile.** After sign-in the bridge loads or makes the key for that account
  (IndexedDB database `codync-device`, one record per `userId`, `extractable: false`), registers it with
  `POST /v1/devices` (`platform: "web"`, name "Chrome on macOS"), and lists the account's computers.
- **Access per computer, MVP: the account flow (§4.2 B)**: *Ask for access* shows the 6-digit code; the user confirms
  it on the computer (desktop app or `codync-host access approve`). A Codync Cloud computer approves by itself
  (`requestAccess`), as for the desktop. The *Ask for access* screen is ported from the iPhone's.
- **Later: the short pairing code** (§8.4). `codync-host pair` already prints a code like `QRTX-4821`; the browser
  redeems it (`GET /v1/pairing-codes/{code}`, Clerk) for the pairing link and pairs over the relay (`pair=<offerId>`,
  §4.1). It reaches a computer in no account (the computer asks, and can join the account) and a headless server
  without a desktop app. It needs `web` added to the host's `pair` platform list (`remote/channel/pairing.rs`), so it
  comes with a host release and a `minHost` for that screen. No camera QR: typing the code is the browser's way.
- **Sign-out** keeps the key and grants, as on the phones; *Forget this browser* (Settings) calls `forgetDevice` on
  each computer, deletes the key and clears the origin. Clearing site data loses the key: the browser asks again.

### XSS and extensions

A non-extractable key can't be copied out, but script running on the app's origin can still *use* it and read
decrypted chats while the tab is open. So the page itself is the boundary:

- **CSP header** on every response: `default-src 'self'`; `script-src 'self'` (no inline, no `eval`,
  `'wasm-unsafe-eval'` only if a dependency needs it); `style-src 'self' 'unsafe-inline'` and
  `img-src 'self' data: blob: https:` as the desktop renderer's CSP has today; `connect-src` the cloud origin, its
  `wss:` and Clerk's Frontend API; `frame-src blob:`; `frame-ancestors 'none'`; `base-uri 'none'`;
  `form-action 'none'`; Trusted Types (`require-trusted-types-for 'script'`) if the renderer's dependencies pass it.
  Whether bundled Clerk JS still loads code or a bot check from Clerk's servers is checked in phase 1; anything it
  needs is allowed by name, never `https:`. Plus `Cross-Origin-Opener-Policy: same-origin`, `X-Content-Type-Options`,
  `Referrer-Policy: no-referrer`, HSTS.
- **No third-party scripts**: Clerk JS and everything else bundled; PostHog by `fetch`, not its SDK.
- **Untrusted content never runs on the origin**: bot output stays Markdown rendered without raw HTML (as today);
  artifacts and PDFs only in sandboxed `blob:` iframes without `allow-same-origin`.
- **Marketplace** with access to the page can read it; nothing in a page stops that. Settings says so in one line,
  and the device is visible and revocable on each computer (Devices) and in the account; an account device's grant
  lasts only while the cloud keeps renewing it (15-minute lease).
- The web device gets the same scopes as a phone. Whether to narrow them (no setup terminal) is [an open decision](../web-client.md#open-decisions).
