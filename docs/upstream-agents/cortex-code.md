# Cortex Code

What Codync works around in Cortex Code (`cortex acp serve`). Rows follow [upstream agent bugs](README.md).

| Behavior | Codync's workaround | Upstream | Remove when |
| --- | --- | --- | --- |
| Not a defect: its notebook tools reuse any Jupyter server already running (`detectExistingJupyterServer`, "Reusing existing server at …"; one it starts is detached and outlives it), so cells run outside an OS sandbox around `cortex` (1.2.70 bundle, 2026-12-14) | `codync_agent::footprint::sandbox_gap`: a Cortex Code plan thread is never sandboxed (plan mode isn't offered for it) | none: its design | Its notebooks run only in a kernel it starts as its own child |
