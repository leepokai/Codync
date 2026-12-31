---
description: Read before you build the web client's `window.codync`, or decide what a desktop feature does in a browser.
---

# Web client: the bridge

A part of [the web client](../web-client.md): what each piece of the desktop's bridge becomes on browser APIs. Proposed, nothing built. A § is a section of the [remote relay](../../reference/remote-relay.md) reference.

## Contents

- [`window.codync` in the browser](#windowcodync-in-the-browser)
- [Host methods a device can't call](#host-methods-a-device-cant-call)
- [Not on the web](#not-on-the-web)

## `window.codync` in the browser

| Bridge | Web |
|---|---|
| `platform`, `appName`, `appScheme`, `appVersion`, `computerName`, `hostPort`, `openedAtLogin`, `debugOpen` | `'web'`, `Codync`, none, the build's version, the browser and OS ("Chrome on macOS"), `0`, `false`, `null` |
| `host.*` (local host: snapshot, install, restart, call, stream) | No local host: `snapshot` answers a fixed `notInstalled` the web build never shows; `install`/`restart` absent. Views hide local-host recovery on `'web'` |
| `channel.call`, `channel.stream`, `channel.onPresence` | Same `RelayChannel`, socket from the browser's `WebSocket` (auth in the URL, see [Cloud changes](../web-client.md#cloud-changes)) |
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
| `app.reportError` | Straight to PostHog error tracking (no host to relay it), under this browser's own analytics setting ([PostHog events](../web-client.md#posthog-events)) |
| `app.openExternal`, `app.copy` | `window.open(url, '_blank', 'noopener')`, `navigator.clipboard.writeText` |
| `app.pickFiles`, `app.readClipboardFiles` | `<input type=file>`, `navigator.clipboard.read()` |
| `app.pickExport`, `app.saveExport` (bot export zips by local path) | Not supported (paths on this computer); hidden on `'web'` |
| `app.setTraySummary`, `showWindow`, `remoteKeyboard` | No-ops (no tray, no app menu) |
| `app.onCommand` | Fed by the page's own key handler: what the app menu sends on the desktop (find, search, toggle sidebar and details, text size, new bot) comes from the same shortcuts in the page, minus the ones the browser keeps for itself |
| `app.resetAllData` | Clears this origin's IndexedDB and `localStorage`, `forgetDevice` first |
| `app.setLaunchAtLogin`, `showInDock`, `showInMenuBar`, `screenAgentState`, `setScreenAgent`, `syncScreenAgent`, `openSettings` | Not supported; their settings rows hidden on `'web'` |
| `app.appearance`, `setAppearance` | `localStorage` + `prefers-color-scheme` |
| `app.authenticate` | Not needed: Clerk redirects back to the page itself |

## Host methods a device can't call

§6.6 keeps some methods to `Caller::Local` (loopback with
the token); the host refuses them from any device. The renderer calls `pairing`, `pairingRequests`, `decidePairing`,
`devices`, `revokeDevice`, `accessRequests`, `decideAccessRequest`, `claimSign`, `unclaim`, `cloudStatus`,
`setCloud`, `setCloudUrl`, `setAssistants`, `mcpClientCreate`, `mcpClientUpdate`, `setAccessRules`,
`setScreenEnabled` and `track`. They are the computer's own screens (show a QR, approve devices, join an account,
cloud and assistant settings, outside apps' MCP clients, access rules, remote screen on or off): hidden on `'web'`
for every computer, done on the computer itself; `track` is replaced by direct events. None needs a host change.
The events subscription sends `client: "web"`: not a phone, so the host keeps sending pushes to the user's phones
while a tab is open (`PhoneClientGuard` counts only `ios` and `android`).

## Not on the web

By design: installing or controlling a host, SSH, Codync Screen and remote screen *of this computer*
(computer use runs on the host, so bots' computer use on the target computer still works), local file paths, the
tray, the notch island, on-device speech. Viewing another computer's screen over WebRTC works in a browser and comes
in a later phase.
