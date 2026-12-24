---
description: Read when a bot on Amp misbehaves, or before you change or drop what Codync works around in it.
---

# Amp

What Codync works around in Amp (`amp-acp` driving `amp`). Rows follow [upstream agent bugs](README.md).

| Behavior | Codync's workaround | Upstream | Remove when |
| --- | --- | --- | --- |
| Not a defect: Amp's `create_thread` can start a thread on a runner (`executor: "runner"`, a long-lived `amp --no-tui`, or an Amp TUI with `amp.remoteThreadCreation.enabled`) through ampcode.com, and that runner runs its tools outside an OS sandbox around `amp` (docs at ampcode.com/docs/cli/runners, read 2026-12-14) | `codync_agent::footprint::sandbox_gap`: an Amp plan thread is never sandboxed (plan mode isn't offered for it) | none: its design | Its threads run only in the calling process, or Codync can turn runners off for a plan |
