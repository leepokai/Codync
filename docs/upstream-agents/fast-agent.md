---
description: Read when a bot on fast-agent misbehaves, or before you change or drop what Codync works around in it.
---

# fast-agent

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Both 0.10.66 wheels register the same console command. The wrapper references `fast_agent_acp.cli`, which its wheel omits. A launch fails before ACP initialization when that entry point wins. | For the pinned package, `registry/uv.rs` starts the implementation's `fast_agent.cli.commands.acp:main` with the installed tool's Python in isolated mode. Existing installs use the same path, without downloading again. | [Wrapper](https://pypi.org/project/fast-agent-acp/0.10.66/) and [implementation](https://pypi.org/project/fast-agent-mcp/0.10.66/) | The registry moves off 0.10.66 and both launch orders work. Other versions already use the normal launcher. |

On Windows with Python 3.12.10, the [wrapper installed last](https://github.com/leepokai/Codync/actions/runs/50769194712/job/156667379467)
failed with the wrapper module missing. The [implementation installed last](https://github.com/leepokai/Codync/actions/runs/50769194712/job/156667379449)
answered. Both environments passed the dependency check. Calling the installed implementation directly answered in
both cases and in the cold and warm cache controls. The earlier CI exits recorded no module name, so they cannot
individually be attributed to this cause.
