---
description: Read before changing workflow script syntax, generated calls or the upgrade from an exported function.
---

# Workflow script format

At most 524,288 characters. `meta` is a literal object the host can read before the run: `name`, `description`, and optional `phases`. The body uses top-level `await` and `return`. The host provides `agent`, `parallel`, `pipeline`, `phase`, `log`, `args`, `approval`, `output`, `budget`, and `workflow`. The optional `args` field of `startWorkflowRun` and `run_workflow` holds a JSON value, including explicit null. It takes precedence over text input. Without it, `args.input` is the trigger payload.

```javascript
export const meta = { name: "Review", description: "", phases: ["Read", "Write"] }

const text = await agent(args.input, { bot: "bot-id", required: true, label: "Read", schema: { type: "string" } })
await approval("Ship?")
await output({ target: "notify", text })
return ""
```

`agent` takes a prompt and options naming the bot. A failed optional agent returns `null` and keeps its error on the step. Generated scripts use `required: true`, so a failed step stops the run. See [workflow execution](../features/workflows/execution.md) for worktree isolation, nested workflows and token budgets. Only required agent calls can become graph steps. A chat output uses `bot` too. Each pipeline stage receives the previous result, the original item and the index. At most 1,000 calls. `parallel` and `pipeline` take at most 4,096 items. The script size and time limits bound stages and phases. The host checks JSON Schema with `jsonschema`. Local references work. Network and file resolution are disabled. There are up to five attempts.

Taken from dynamic workflows: the orchestration itself does not spend a model call; `meta` is a literal; an agent output can carry a schema; `parallel` is a barrier; `pipeline` advances each item as soon as its preceding stage finishes and returns results in input order; a replay returns a finished `agent()` from the cache. Judgment stays in the bot's prompt. Order, preconditions and the stop rule stay in the host.

Not taken: renaming the trigger command, an orchestrator model turn, `Date.now`, `Math.random`, reading files, starting processes, or network access.

## Upgrade

At schema 28, takeover interrupts unfinished runs and their steps before polling any trigger. A retry uses the saved run snapshot. The host rewrites direct calls in scripts, versions and run snapshots, keeping the old script in a version before publishing the new file. A second takeover skips converted files. A pipeline callback that used the second parameter for the index gets a placeholder for the original item.

If conversion cannot prove which bot an expression refers to, the file stays unchanged. The workflow is paused and its summary carries the reason in `fileProblem`. A new save must pass validation before the host clears that problem. A trigger edit alone cannot clear it. External edits still require the local user's approval.

## Replay and step results

A script run is a child process, `codync-host workflow-script`, not a turn on the host's async runtime. The parent sends the frozen script and input once. Each subsequent JSON line settles a promise in the same realm. The parent limits each exchange to 2 seconds (`SCRIPT_WALL`) including pipe I/O. The time an agent or a person takes to answer does not count. Stop, retry and completion release the child. After 10 idle minutes, the pool releases it too.

`workflow_script_calls` records the SHA-256 digest of each requested call beside its step ID, in the step's insertion transaction. `workflow_script_settled` orders results by database sequence. The result stays in the step. A new child consumes the results in that order, checking the digest at each call before any new work leaves the host. An older run without digests uses its existing step times. A retry marks the superseded attempt with a suffixed node ID. Replay waits for its replacement before consuming any saved answers that depend on it. A failed output still fails the run after other steps settle. A mismatch fails the run. A draft that fails schema validation stays on the running step until the retry succeeds or fails. It never settles the promise.

The `workflow_json_args` table marks runs with explicit JSON arguments. The value stays in the run payload. `workflow_timers` keeps a deadline for each `setTimeout` call. The host wakes timers in deadline order on its one-second tick. `clearTimeout` cancels the callback. Both events participate in replay without adding canvas steps.
