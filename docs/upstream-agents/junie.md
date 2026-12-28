---
description: Read when a bot on Junie misbehaves, or before you change or drop what Codync works around in it.
---

# Junie

What Codync works around in Junie (`junie --acp=true`). Rows follow [upstream agent bugs](README.md).

| Behavior | Codync's workaround | Upstream | Remove when |
| --- | --- | --- | --- |
| Not a defect: `connectToIde` (on by default) links Junie to a running JetBrains IDE with its plugin (found through `~/.junie/instances`, paired in the IDE), which runs builds, tests and renames for it (`RunBuildRpcAction`, `RenameElementRpcAction`) outside an OS sandbox around `junie` (4289.3 bytecode, 2026-12-14) | `codync_agent::footprint::sandbox_gap`: a Junie plan thread is never sandboxed (plan mode isn't offered for it) | none: its design | Codync can start a plan thread with the IDE link off and the check proves it holds |
