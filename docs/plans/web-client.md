---
description: Read before you build Codync in a browser, or change what the desktop renderer, the relay or the cloud would need for it.
status: proposed
updated: 2026-12-28
---

# Web client

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Detail pages](#detail-pages)
- [What already exists](#what-already-exists)
- [Architecture](#architecture)
- [Cloud changes](#cloud-changes)
- [Host changes and compatibility](#host-changes-and-compatibility)
- [Where it runs](#where-it-runs)
- [Which computers](#which-computers)
- [Cross-platform rules](#cross-platform-rules)
- [Phases](#phases)
- [PostHog events](#posthog-events)
- [Try-it demo (separate option)](#try-it-demo-separate-option)

## Goal

Someone uses Codync from a browser without installing an app, with their own computer or a [Codync Cloud](../features/codync-cloud.md) computer. The browser is only a client and reaches the host over the relay's end-to-end encrypted channel. Done when a signed-in browser lists the account's computers, gets access to one and chats with its bots.

## Decided

These are the plan's own choices, made when it was written. The maintainer hasn't said yes to them on record.

- 2026-12-14: The web client is the desktop renderer with a third bridge, not a new app. Why: the renderer already runs in a browser for the website's demo.
- 2026-12-14: It counts as a build of the desktop client in the cross-platform rules, never a fork of a view. Why: a fifth client would repeat the desktop's rule for the desktop's code, and a best-effort build would break silently ([the options](#cross-platform-rules)).
- 2026-12-14: The host doesn't run inside the browser. Why: agents need a real machine, their logins, files and processes, and a tab that closes stops them.
- 2026-12-14: Every computer is reached over the relay channel. Why: a browser has no loopback host, and a LAN `ws://` address is mixed content from an `https` page.
- 2026-12-14: Sign-in is required. Why: pairing over the relay without an account is refused, and the browser has no other route.
- 2026-12-14: Access to a computer goes through the account flow with its 6-digit code first, and the short pairing code later. Why: the pairing code needs a host release and a `minHost`.
- 2026-12-14: The device key is a non-extractable WebCrypto Ed25519 key, and a browser without it gets a "use a newer browser" page. Why: a fallback key could be exported.
- 2026-12-14: SHA-256 and HKDF come from `@noble/hashes`, not WebCrypto. Why: WebCrypto's are async and would ripple through `FrameCodec`.
- 2026-12-14: Every script is bundled, PostHog goes by `fetch` to the app's own `/e` path, and untrusted content never runs on the origin. Why: a script on the origin can use the key and read open chats, so the page itself is the boundary.
- 2026-12-14: `Codync-Sig` and `Codync-App` are taken from the URL on the device socket's route only. Why: a browser can't set headers on a WebSocket.
- 2026-12-14: It lives at `app.codync.dev` and `app-dev.codync.dev`, an origin of its own. Why: the website's scripts never share an origin with the keys.
- 2026-12-14: Cloudflare Workers static assets serve it, not Vercel. Why: its origin and headers stay next to the cloud that serves its API.
- 2026-12-14: The version is the release's, and `minHost` the desktop app's. Why: it is the same renderer and protocol.
- 2026-12-14: `app.codync.dev` opens only after phase 1 has run on dev with real computers and Codync Cloud. Why: not recorded.

## Parts

| Part | State | Pull request |
|---|---|---|
| 1. Chat with an account computer, with the [cloud changes](#cloud-changes) and [PostHog events](#posthog-events) | open | |
| 2. Settings and bots, *Forget this browser*, artifacts and PDF previews | open | |
| 3. Live: tab notifications, voice calls, setup terminals, another computer's screen | open | |
| 4. Polish: installable PWA, Web Speech dictation, phone-size layout | open | |

What each holds: [phases](#phases).

## Open decisions

- Whether to build it at all. No recommendation yet.
- What the account's other devices see or confirm when a browser is added. No recommendation yet.
- Whether a browser device gets narrower scopes than a phone (no setup terminal, no secrets). No recommendation yet; the plan starts with the phone's.
- Whether a computer's owner can turn browser devices off for that computer, as a host setting. No recommendation yet.
- Whether Web Push for alerts with no tab open is worth a push path of the relay's own. No recommendation yet; the phones already get them.
- Whether phase 1 ships to `main` with the rest hidden behind `'web'` checks, or waits for phase 2. No recommendation yet.

## Not doing

- A host in the browser as the product: at most [a try-it demo](#try-it-demo-separate-option), which is worth it only if the scripted one proves too thin.
- Installing or controlling a host, SSH, local file paths, the tray, the notch island and on-device speech: a browser has no equivalent ([what is left out](web-client/bridge.md#not-on-the-web)).
- A direct `wss://` route to a computer with an HTTPS address: it would work and can come later.

## Detail pages

- [The bridge](web-client/bridge.md): before you build `window.codync` on browser APIs.
- [Keys, sign-in and the page's own safety](web-client/keys-and-security.md): before you touch crypto, the device key or the content security policy.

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
