# Web client

Status (2026-12-14): proposed, nothing built. Use Codync from a browser without installing an app: the browser is only
a client, and reaches a host over the relay's end-to-end encrypted channel, either the user's own computer or a
[Codync Cloud](codync-cloud.md) computer. The recommended options are marked as decisions. What is still open is under [Open questions](#open-questions).

Running the whole host inside the browser (an emulated Linux such as unkernel) is not the product path: agents need a
real machine, their logins, files and processes, and a tab that closes stops them. It stays a separate idea for a
try-it demo ([Try-it demo](#try-it-demo-separate-option)).

Sources of truth this plan relies on: [desktop app](../architecture/desktop-app.md),
[overview](../architecture/overview.md),
[remote relay](../reference/remote-relay.md) (§3 keys, §4 pairing and account access, §5 Codync-Sig, §6 channel and
§6.6 method permissions, §7 relay, §8.4 pairing codes),
[compatibility](../reference/compatibility.md), [analytics](../features/analytics.md),
[environments and deployment](../guides/environments-and-deployment.md).

## What already exists

- **The desktop renderer already runs in a browser.** `apps/desktop/vite.demo.config.ts` builds
  `src/renderer` with a browser `window.codync` (`src/renderer/demo/bridge.ts`) over an in-memory `FakeHost`; the
  website serves it at `/demo/desktop/`. The web client is the same move with a real bridge.
- **The relay channel is already TypeScript.** `apps/desktop/src/main/channel/relay-channel.ts` (the iPhone's
  `ChannelTransport`, relay only) has no Node imports; only its socket dial and `crypto.ts` do.
- **The desktop already reaches computers over the relay**, but only the account's Codync Cloud computers
  (`main/channel/`, `store/cloud-attachments.ts`); its own computer goes through loopback, other computers through
  SSH, and other account computers' *Ask for access* rows show status only. The phones have the full account access
  flow (§4.2 B: Ask for access, the 6-digit code confirmed on the computer).

## Architecture

The web client is **the desktop renderer with a third bridge**, not a new app:

| Piece | Where |
|---|---|
| Build | `apps/desktop/vite.web.config.ts`, beside the demo's: root `src/renderer/web/`, output `apps/desktop/dist-web/` |
| Bridge | `src/renderer/web/bridge.ts`: `window.codync` on browser APIs, imported before the renderer (as the demo does) |
| Channel | `src/main/channel/relay-channel.ts` and `crypto.ts` move to `src/shared/channel/` so main and web share one copy |
| Account | `src/renderer/web/account.ts`: Clerk in the browser (`@clerk/clerk-js`, bundled, not from a CDN) |
| Device key | `src/renderer/web/device-key.ts`: a non-extractable Ed25519 `CryptoKey` in IndexedDB |
| Platform | `CodyncBridge.platform` gains `'web'`; views branch on it where a feature has no browser equivalent |

Every computer is reached the same way in the MVP: the relay channel. The browser has no loopback host (an `https`
page can't use the host's bearer API, which has no CORS by design), and LAN `ws://` addresses are mixed content from
an `https` page. A direct `wss://` route to a computer with an HTTPS address (`CODYNC_EXTERNAL_URL`, Tailscale HTTPS)
would work and can come later. So the renderer's computer list in the web build is
the account's computers (`GET /v1/computers`), each attached through `channel` once this browser has access.

### `window.codync` in the browser

| Bridge | Web |
|---|---|
| `platform`, `appName`, `appScheme`, `appVersion`, `computerName`, `hostPort`, `openedAtLogin`, `debugOpen` | `'web'`, `Codync`, none, the build's version, the browser and OS ("Chrome on macOS"), `0`, `false`, `null` |
| `host.*` (local host: snapshot, install, restart, call, stream) | No local host: `snapshot` answers a fixed `notInstalled` the web build never shows; `install`/`restart` absent. Views hide local-host recovery on `'web'` |
| `channel.call`, `channel.stream`, `channel.onPresence` | Same `RelayChannel`, socket from the browser's `WebSocket` (auth in the URL, see [Cloud changes](#cloud-changes)) |
| `account.*` | Clerk JS: sign-in by redirect (Apple, Google, GitHub), `token()` from the session; `deleteAccount` through Clerk |
| `cloud.request` | `fetch` to the cloud's `/v1` with the Clerk JWT and Codync-Sig from the WebCrypto key |
| `cloud.requestAccess` | Codync Cloud computers only, as now. The user's own computers need the phone's flow (commit, wait for the host's nonce, reveal, show the 6-digit code): renderer logic over `cloud.request`, ported from the iPhone, since `requestAccess` returns only a status |
| `speech.*` | `available: false` in the MVP; calls use OpenAI / Gemini on the user's key, as on Linux (later: Web Speech API) |
| `ssh` | Not supported (no sockets in a browser) |
| `notifications.*` | Later: the Notification API while the tab is open; `supported: false` in the MVP. Web Push needs a push service of the relay's own, out of scope |
| `island.*` | `supported: false` (no window outside the tab) |
| `updates.*` | `supported: false`: a reload serves the latest deploy |
| `artifacts.show/openInBrowser`, `previews.*` | Artifact HTML and PDFs in a sandboxed `<iframe sandbox>` with a `blob:` URL (no `allow-same-origin`), so they never run on the app's origin |
| `files.begin/write/finish/cancel` | Downloads through the File System Access API where present, else a `Blob` + `<a download>` |
| `textMenu.*` | No-ops, as in the website's demo: a browser opens its own menu on a text field |
| `app.attended/onAttended` | `document.visibilityState` + focus (keeps the channel rule: open only while someone looks) |
| `app.reportError` | Straight to PostHog error tracking (no host to relay it), under this browser's own analytics setting ([PostHog events](#posthog-events)) |
| `app.openExternal`, `app.copy` | `window.open(url, '_blank', 'noopener')`, `navigator.clipboard.writeText` |
| `app.pickFiles`, `app.readClipboardFiles` | `<input type=file>`, `navigator.clipboard.read()` |
| `app.pickExport`, `app.saveExport` (bot export zips by local path) | Not supported (paths on this computer); hidden on `'web'` |
| `app.setTraySummary`, `showWindow`, `remoteKeyboard` | No-ops (no tray, no app menu) |
| `app.onCommand` | Fed by the page's own key handler: what the app menu sends on the desktop (find, search, toggle sidebar and details, text size, new bot) comes from the same shortcuts in the page, minus the ones the browser keeps for itself |
| `app.resetAllData` | Clears this origin's IndexedDB and `localStorage`, `forgetDevice` first |
| `app.setLaunchAtLogin`, `showInDock`, `showInMenuBar`, `screenAgentState`, `setScreenAgent`, `syncScreenAgent`, `openSettings` | Not supported; their settings rows hidden on `'web'` |
| `app.appearance`, `setAppearance` | `localStorage` + `prefers-color-scheme` |
| `app.authenticate` | Not needed: Clerk redirects back to the page itself |

**Host methods the renderer calls that a device can't.** §6.6 keeps some methods to `Caller::Local` (loopback with
the token); the host refuses them from any device. The renderer calls `pairing`, `pairingRequests`, `decidePairing`,
`devices`, `revokeDevice`, `accessRequests`, `decideAccessRequest`, `claimSign`, `unclaim`, `cloudStatus`,
`setCloud`, `setCloudUrl`, `setAssistants`, `mcpClientCreate`, `mcpClientUpdate`, `setAccessRules`,
`setScreenEnabled` and `track`. They are the computer's own screens (show a QR, approve devices, join an account,
cloud and assistant settings, outside apps' MCP clients, access rules, remote screen on or off): hidden on `'web'`
for every computer, done on the computer itself; `track` is replaced by direct events. None needs a host change.
The events subscription sends `client: "web"`: not a phone, so the host keeps sending pushes to the user's phones
while a tab is open (`PhoneClientGuard` counts only `ios` and `android`).

Not on the web, by design: installing or controlling a host, SSH, Codync Screen and remote screen *of this computer*
(computer use runs on the host, so bots' computer use on the target computer still works), local file paths, the
tray, the notch island, on-device speech. Viewing another computer's screen over WebRTC works in a browser and comes
in a later phase.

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
- **Extensions** with access to the page can read it; nothing in a page stops that. Settings says so in one line,
  and the device is visible and revocable on each computer (Devices) and in the account; an account device's grant
  lasts only while the cloud keeps renewing it (15-minute lease).
- The web device gets the same scopes as a phone. Whether to narrow them (no setup terminal) is an open question.

## Cloud changes

All additive, in `cloud/`:

1. **Codync-Sig on WebSocket upgrades from a URL parameter.** A browser can't set headers on `new WebSocket()`, and
   `/v1/relay/device/{id}` reads `Codync-Sig` and `Codync-App` from headers. Accept `sig=` and `app=` query
   parameters on that route only; the signed request target is the path and query without `sig` (§5 gains one
   line and a vector). The nonce is single-use and the timestamp lives 5 minutes, so a logged URL can't be replayed.
2. **CORS for `/v1`** from the app's origin only (an allowlist per environment, `APP_ORIGINS`), with `OPTIONS`
   preflights, `Authorization`, `Content-Type`, `Codync-Sig`, `Codync-App` allowed.
3. **`web` as a device platform** in `POST /v1/devices` and in `parseApp` (`Codync-App: web/2.x.y`), so app floors
   and version records cover it.
4. Clerk: the app's origin added to the instance's allowed origins and redirect URLs (dev and main instances), a
   prerequisite set in Clerk before the cloud change merges.

## Host changes and compatibility

- The account flow needs no new host method: the host learns devices from the cloud. Two small host changes:
  `analytics.rs` maps `web` as a client, and the host's device list shows a browser device with its own icon.
  The QR `pair` platform list (`remote/channel/pairing.rs`) stays as it is, since the web client never pairs by QR.
- **`minHost`**: the web client sends the desktop app's `minHost` (same renderer, same protocol); older hosts that
  pass it work unchanged. No `minApp` change: nothing is renamed or removed.
- The `Codync-App` header (in the URL for sockets) carries `web/<version>`, so the cloud's soft update for Codync
  Cloud computers covers the web client like the other apps.

## Where it runs

- **`app.codync.dev`** (main) and **`app-dev.codync.dev`** (dev): its own origin, separate from `codync.dev`, so the
  website's scripts (analytics, docs, the demo) never share an origin with the keys. The Clerk production instance is
  `clerk.codync.dev`; whether its session cookie is scoped to `codync.dev` (shared with the website) is checked when
  building phase 1. Either way the session is not the device key: a stolen session can ask for access to the user's
  own computers, which still takes the 6-digit check on the computer.
- **Cloudflare Workers static assets**, deployed from CI like `cloud/`: a push to `dev` that changed the web build
  deploys `app-dev`, a push to `main` deploys `app` before Auto Tag, each with its environment's token; headers
  (CSP and the rest) set by the Worker, not `<meta>`. Not Vercel: `web/` stays the website, and the client's
  origin and headers stay next to the cloud that serves its API.
- The build is part of `apps/desktop`, so a change to it bumps the version like any app change, and the web
  client's version is the release's.

## Which computers

One client, one list: the account's computers from `GET /v1/computers`. The user's own computers appear with
*Ask for access* until approved; Codync Cloud computers attach by themselves and can be woken (presence `waking`).
A signed-in user with no computer sees two ways forward: install Codync on a computer (download link), or start a
Codync Cloud computer (the existing setup flow, `cloud.request`).

## Cross-platform rules

Options:

1. **A fifth client** with its own row in apps/AGENTS.md's cross-platform rule. Duplicates the desktop's rule for code that
   is the desktop's.
2. **A build of the desktop client** (recommended, adopted): every desktop UI change already reaches the web build;
   apps/AGENTS.md's desktop line gains "and the web build (`platform: 'web'`)", and `npm run typecheck` / the Playwright
   suite build and run it too. Differences go through `window.codync.platform === 'web'`, never a fork of a view,
   which is the rule the desktop already has for macOS, Linux and Windows.
3. **Outside the rules** (best effort). The web build would break silently on every desktop change.

The apps/AGENTS.md line changes when the first phase lands, not with this plan.

## Phases

1. **MVP: chat with an account computer.**
   - `vite.web.config.ts`, `src/renderer/web/bridge.ts`, shared `channel/` and `crypto.ts` (vectors pass in Node and
     the browser).
   - Sign-in (Clerk JS), device key in IndexedDB, device registration.
   - Computer list, *Ask for access* with the 6-digit code, Codync Cloud computers attached and woken.
   - Bot list, chats, thread list and threads, sending, approvals, file attach and download.
   - Cloud changes 1–4; deploy to `app-dev.codync.dev`; PostHog events.
2. **Settings and bots**: bot settings, models, MCP servers, routines, memory, usage; *Forget this browser*;
   artifacts and PDF previews in sandboxed frames.
3. **Live**: tab notifications (Notification API), voice calls on OpenAI / Gemini keys, setup terminals, viewing
   another computer's screen over WebRTC.
4. **Polish**: installable PWA (offline shell only, never cached chats), Web Speech API dictation, phone-size layout.

`app.codync.dev` (main) opens after phase 1 has run on dev with real computers and Codync Cloud.

## PostHog events

The web client has no loopback host for `track`, so it sends app-level events straight to PostHog like the phones
(no SDK: `fetch` to the app Worker's own `/e` path, forwarded to PostHog as the website's is, so `connect-src` stays the app's origin, the cloud and Clerk), with `app: "web"`. The setting is per device as on
the phones: on unless turned off in this browser's Settings (`localStorage`), turning it off drops the queue, and the
same rules apply (feature use only, never content). Host-side events (`api::dispatch`) already cover what it does on a computer. New events:

| Event | When | Properties |
|---|---|---|
| `web_opened` | the page loads signed in | `browser`, `os` |
| `web_signed_in` / `web_sign_in_failed` | sign-in ends | `provider`; failure `reason` (category) |
| `web_device_key_failed` | the key couldn't be made or loaded | `reason`: `unsupported`, `storage`, `other` |
| `web_access_requested` / `web_access_decided` | *Ask for access* starts / the computer answers | `kind`: `own` or `cloud`; `outcome` |
| `web_channel_failed` | a channel couldn't open | `reason`: `refused`, `offline`, `handshake`, `version` |
| `web_unsupported_browser` | no WebCrypto Ed25519 | `browser` |

Catalog entries in [analytics events](../reference/analytics-events.md) land with phase 1.

## Try-it demo (separate option)

Not the product path. Today's website demo already runs the renderer on a scripted `FakeHost`. A step further would
run a real `codync-host` in the browser on an emulated Linux (unkernel or similar) with aimock standing in for the
agents: a visitor would see real host behavior with no account and nothing installed. Its costs: a large download,
slow start, emulator quirks, and keeping aimock's scripts believable; it can't run a real agent. Worth doing only if
the scripted demo proves too thin; it shares nothing with the web client beyond the renderer.

## Open questions

- Codync Cloud computers approve the account's devices by themselves (no 6-digit check), so a stolen Clerk session
  reaches them from any browser. True for every client today; a web client makes a browser the easiest place to try.
  Ask on another of the account's devices first, or show new devices on the others?

- Narrow a browser device's scopes (no setup terminal, no secrets) or keep the phone's?
- Should a computer's owner be able to turn browser devices off for that computer (a host setting)?
- Web Push for alerts while no tab is open: worth a push path of the relay's own, given the phones already get them?
- Ship phase 1 to `main` with the desktop's full feature list hidden behind `'web'` checks, or wait for phase 2?
