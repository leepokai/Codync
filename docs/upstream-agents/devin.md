# Devin CLI

What Codync works around in Devin CLI (`devin acp`). Rows follow [upstream agent bugs](README.md).

| Behavior | Codync's workaround | Upstream | Remove when |
| --- | --- | --- | --- |
| Not a defect: `devin acp` can run its session in the daemon every `devin` command shares (`devin daemon`: "the background agent daemon that `acp` clients share"), chosen by `--process-model daemon` or `process_model` in its `config.json`; a daemon an earlier run started outlives it and the next run relays to it (`relaying to daemon …`, 3000.17.16, 2026-12-14), so an OS sandbox around `devin acp` doesn't hold its tools | `codync_agent::footprint::sandbox_gap`: a Devin plan thread is never sandboxed (plan mode isn't offered for it) | none: its design | Codync starts plan threads with `--process-model in-process` and the check proves it holds |
