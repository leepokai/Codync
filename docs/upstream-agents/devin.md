# Devin CLI

What Codync works around in Devin CLI (`devin acp`). Rows follow [upstream agent bugs](README.md).

| Behavior | Codync's workaround | Upstream | Remove when |
| --- | --- | --- | --- |
| Its background cache refresh (`cache_keepalive`, changelog 3000.6.14) comes from Devin's server-side model config, with no documented setting to turn it off (an undocumented `DEVIN_CACHE_KEEPALIVE_MAX_PINGS` in the 3000.17.20 binary, not used) | none: *Keep the cache warm* shows on and read-only for Devin (`codync_agent::warming`, `Control::Agent`) | Not reported yet | Devin documents a switch for it |
| Not a defect: `devin acp` can run its session in the daemon every `devin` command shares (`devin daemon`: "the background agent daemon that `acp` clients share"), chosen by `--process-model daemon` or `process_model` in its `config.json`; a daemon an earlier run started outlives it and the next run relays to it (`relaying to daemon …`, 3000.17.16, 2026-12-14), so an OS sandbox around `devin acp` doesn't hold its tools | `codync_agent::footprint::sandbox_gap`: a Devin plan thread is never sandboxed (plan mode isn't offered for it) | none: its design | Codync starts plan threads with `--process-model in-process` and the check proves it holds |
