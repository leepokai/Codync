---
description: Read when a step needs the tray, the approval island, system banners, widgets, a QR or a physical device.
---
# What Computer Use covers

Computer Use (cua-driver, in the background: never bring an app to the front) checks only these steps. Tag them `@native` in the change's e2e list. Everything else uses Playwright or Maestro. If cua-driver fails, stop and ask the user to reconnect it with `/mcp`.

- **Desktop**: the tray or menu bar icon and its menu; the approval island's global shortcut (not in a headless sandbox, like every step that needs a window: [what a headless run can't show](headless.md)); system notification banners; macOS privacy prompts (screen recording, notifications); Clerk sign-in in the system browser and the `codync-dev://` callback back into the app; anything that needs the packaged `Codync Dev.app` (Codync Screen, computer use, `SMAppService`).
- **Phones**: how system alerts and notification banners look; the desktop QR pairing (Computer Use reads the QR on the Mac, Maestro finishes on the phone; the QR needs the packaged app or a headed run); widgets, Live Activity and the Dynamic Island.

**Covered by none of them**, so check on a physical device and say so in the report: microphone and voice-call audio ([a recording](../../features/on-device-speech/checking.md) tests recognition), and real APNs delivery (a simulator only simulates it with `xcrun simctl push`).
