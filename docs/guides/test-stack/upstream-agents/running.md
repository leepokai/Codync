---
description: Read before you start agent-upstream by hand, in CI or on this computer.
---
# Running the upstream check

**In CI.** A manual run (`workflow_dispatch`) takes `only` and `scenario` inputs, the same as `--only` and `--scenario`: one that names no backend of `accepted.json`, or scenarios none of the chosen agents runs, fails instead of passing on nothing, and a targeted run reports as `agent-upstream / check (targeted)` in a concurrency group of its own, so it neither cancels nor stands in for the release gate's full check.

**On this computer.** To run it on this computer for interactive debugging (never as evidence: [real agents](../real-agents.md)), only on agents already installed there ([agents on this computer](../real-agents.md#agents-on-this-computer): `--only <backend>` per installed agent, since `--all` also downloads registry agents the computer doesn't have; one agent at a time, each scenario a few seconds to a minute, and it prints the seconds each agent took and in all; it starts each agent in a home of its own, never on your logins, without your shell's provider keys; `--only <backend>` runs one agent and `--scenario <name>[,<name>…]` only those scenarios):

```sh
cd host && cargo build --bin codync-host
cd ../tools/agent-upstream && npm ci && node check.mjs ../../host/target/debug/codync-host --only <backend>  # once per installed agent
```
