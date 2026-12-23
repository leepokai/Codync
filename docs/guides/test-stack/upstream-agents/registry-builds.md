---
description: Read when the npm-build scenario or registry/real.rs fails, or a registry build won't start on Windows.
---
# Registry builds on Linux and Windows

On Linux and Windows, `registry/real.rs` also checks Pi, fast-agent and [minion-code](../../../upstream-agents/minion-code.md).
The CI runner installs each registry build, resolves its command again and times ACP initialization against a warm
`npx` or `uvx` launch. Both warm-ups are reported separately from the timed launches. A failed start reports a fixed
category from the ACP exit notification, keeping child stderr and command lines out of the report. On Windows,
fast-agent 0.10.66 has [failed to import a module on both installed starts](https://github.com/leepokai/Codync/actions/runs/50753144208/job/156614458527)
while both `uvx` starts answered. The [Windows entry-point comparison](../../../upstream-agents/fast-agent.md) isolates the conflicting launchers.
The check installs real agents. Run it only in CI, with the full suite or by selecting
`only=pi` and `scenario=npm-build`.
