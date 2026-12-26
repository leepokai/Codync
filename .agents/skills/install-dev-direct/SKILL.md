---
name: install-dev-direct
description: Install Codync Dev on this Mac, the connected iPhone and the Mac mini when the user requests install-dev-direct, install dev direct or the alternate Mac mini route. For ordinary installs use install-dev.
---

# Install Codync Dev over the alternate Mac mini route

From the requested checkout, follow the [install-dev skill](../install-dev/SKILL.md) for sync, device handling, waiting and reporting. Replace its install command with:

```sh
python3 tools/run-long.py --limit 1200 -- 'tools/install-dev-direct.sh'
```

For a connection check alone run `tools/install-dev-direct.sh --check` without syncing or installing. If the local `mac-mini-direct` SSH alias fails, report the failure. Keep the selected route and leave SSH and VPN setup on the developer's machine.
