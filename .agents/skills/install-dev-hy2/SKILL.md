---
name: install-dev-hy2
description: Install Codync Dev on this Mac, the connected iPhone and the Mac mini when the user requests install-dev-hy2, install dev hy2 or the alternate Mac mini route. For ordinary installs use install-dev.
---

# Install Codync Dev over the HY2 Mac mini route

From the requested checkout, follow the [install-dev skill](../install-dev/SKILL.md) for sync, device handling, waiting and reporting. Replace its install command with:

```sh
python3 tools/run-long.py --limit 1200 -- 'tools/install-dev-hy2.sh'
```

For a connection check alone run `tools/install-dev-hy2.sh --check` without syncing or installing. If the local `mac-mini-hy2` SSH alias fails, report the failure. Keep the selected route and leave SSH and VPN setup on the developer's machine.
