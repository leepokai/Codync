---
description: Read when converting workflow scripts to canvas nodes or changing parsing, replay or script isolation.
---

# Workflow scripts

## Script and canvas

`codync_workflow::script` parses source, validates literal requests against a caller-supplied harness lookup and builds previews without opening the host database. The host supplies its own catalog for every parse and checks the request against the actual starter and fallback chain before execution. A parsed request carries no credentials or permissions.

The canvas and the script are two faces of one workflow. A person draws on the desktop. A bot reads and rewrites the script. The host stores one `revision`. Triggers (manual, schedule, webhook), pause, secrets and keep-awake follow the trigger nodes. They are not written into the script. The script is the body after a trigger fires.

`workflows.source` is `graph` or `script`. A run's `source` is a different field: `manual`, `schedule` or `webhook`. `workflow_runs.exec` is `graph` or `script`, copied when the run starts. Do not fold these into one enum.

- Saving a `graph` canvas keeps `graph` and regenerates `script_text`. Execution uses `walk.rs`. The generated script is for people and for bots. It is not executed again.
- Saving a `script` canvas may change triggers, annotations and strokes. `saveWorkflowGraph` rejects a body node (prompt, agent, condition, approval, output) with `This workflow is a script. Edit the script to change its steps.` A save that passes does not change `script_text` or `source`.
- Saving a script from a bot or the script panel parses it first. Identical text and unchanged triggers do not bump `revision`. A script in the static subset compiles back to body nodes and `source` becomes `graph`. Anything else that passes the checks stays `source = script` and runs by replay.
- The two executors do not run the same run.

The static subset is the shape the canvas can already draw (`host/crates/workflow/src/script_draw.rs`): prompts, `agent`, `approval` and `output` one after another, and conditions with any number of steps on each side, further conditions included. `parallel`, `pipeline`, loops, `phase`, `log`, arrow functions and `.map` make a dynamic script. The canvas does not split that body into draggable nodes.

Every trigger has a text line to each step that reads `args.input`. When the first step doesn't read it, every trigger has an order line to that step, so a schedule or a webhook starts it too. Only reading a script draws that line: a step left unconnected on the canvas runs with the whole workflow, not from a trigger.

A condition is an `if` that asks `a.includes("x")`, `a === "x"`, `match(a, "x")` or `a.trim() === ""`. Its lines on the canvas:

- The first step on a side takes that side's one line. It is a text line when the step reads exactly what the condition tested, else an order line beside the step's own text lines.
- A later step takes its text lines, and an order line from the step before it when it doesn't read that one.
- A step after both sides reads a `let` each side sets to a text it hands on, with a line from each side.

Any open text line starts a step ([walking](execution.md#walking)), so some orders have no lines, and such a script stays a script: a later step on a side that reads both the step before it and a text from before the condition, and a step after a condition that doesn't read a text each side hands on (a `return` on a side is one reason). So does a script whose output shows words of its own, because an output has no text field, and one that returns a call it doesn't await, such as `return output(…)`. A step's words reach its bot apart from the text it reads, so a sum of more than two parts is drawn only when an empty line ends its words (`"Look." + "\n\n" + args.input`); `"words" + text` always is.

The generated script makes the calls the canvas makes and leaves nothing out, but not every canvas can be drawn from it again. One with two conditions beside each other can't, nor one where a line from before a condition leads past it or into a side beside the side's own text (its script lists every step with a test of what reached it). Saving such a script makes the workflow a script. Scripts the host wrote before 2.65 said less than their canvas, and one of those is written again when it is read (`script::current`).

Compiling back onto the graph keeps trigger ids, positions, schedules and webhook secrets. Annotations and strokes stay. So does a line back to an earlier step, which a script has no words for, unless its side of the condition leads somewhere else now. A `// @node <id>` comment reuses that id when the kind matches. Otherwise the body nodes get new ids, in columns starting at x = 480, then +400, y = 80. Triggers are not moved back to x = 80.

See [workflow script format](../workflow-script-format.md) for the syntax, conversion and limits.

### How a dynamic script runs

The host starts a memory-capped child for each live script. Only the child calls `codync_workflow::runtime::answer` in production. The library runs one Boa realm per thread, emits pending calls and advances promises from recorded replies. A second engine on that thread is refused while the first holds its promises. The host checks the declared actions, applies permissions, stores outcomes and delivers results. The library cannot enforce an operating-system deadline or memory cap. Use `cargo test -p codync-workflow --test runtime` from `host/` to run the trusted in-memory examples.

Each run keeps one child process. See [replay and step results](../workflow-script-format.md#replay-and-step-results) for its lifetime, deadlines and restart behavior. On Unix the child sets `RLIMIT_AS` to the address space it already uses plus 128 MiB (`SCRIPT_MEMORY`). On Windows the job object's `JOB_OBJECT_LIMIT_PROCESS_MEMORY` is the memory already committed plus that same allowance. An absolute 128 MiB cap is smaller than the host binary, so the child would die before it could reply. The host's plain `main` dispatches `workflow-script` (`workflows::script_child`) before `host_main` starts the tokio runtime, so the child sets its cap with one thread: under `#[tokio::main]` the runtime's worker threads were still starting and could abort the child, which showed only as `This workflow's script didn't finish` (#784). A child that gives no reply sends `workflow_script_failed` ([analytics events](../../reference/analytics-events.md)). Tests call the interpreter in-process, because the test binary is not the host command.

The child allows `RegExp`, `Set`, `Map` and console logging. The parent enforces the slice deadline even during native calls and regular expressions. Boa limits recursion to 512 and the operand stack to 10,240. The runtime's `match()` uses the linear `regex` crate.

The child does not run while the workflow gate is held. `run::start` holds the gate for the check and the insert, drops it, then replays. Settle, decide, recover and retry do the same: the database change is under the gate, the replay is after it. A graph walk stays under the gate. The mutex is not reentrant, so a caller that already holds the gate must not call `start`.

A value returned to the host is walked in JavaScript to a depth of 32 (`SCRIPT_JSON_DEPTH`) before `to_json`. Deeper than that is `too deep`.

### Parsing is not the sandbox

`check` rejects source whose bracket depth outside strings and comments is above 64 (`SCRIPT_PARSE_DEPTH`), then parses on an 8 MiB thread. The static walk visits `for`, `for...in`, `for...of`, `try` and `switch` bodies, so `eval` inside them is rejected at save. A script can use the names it makes itself: what it declares (destructured or not), a loop's variable, a function's parameters and what `catch` caught. That walk is a filter. The limits above are the sandbox. A script that passes the walk can still be stopped by the wall clock or memory cap.

### How a bot changes one

The built-in workflows MCP server lets local bots and ordinary local threads list and run any workflow on this computer. Only the creator can read or save its script through these tools. For other workflows, including human-created ones, `runOnly` listings omit scripts and history. The host sends the result back to the caller. Canvas chats stay bound to one workflow.

`save_workflow` and `run_workflow` follow the caller's mode and network ceiling. Canvas chats always ask. Explicit approval steps still wait for a decision. The card is clipped to the manage-tool limit (`MAX_CARD_DETAIL`) instead of refusing a long script. A save card names the title, the length, the triggers the save gives (a new workflow's always, a schedule in words), and that a new workflow starts enabled. The triggers are checked before the card, so the user isn't asked for a save that then fails on them. A run card says the workflow can message the bots in its steps, including their tools and computer use. The Workflows MCP timeout is the approval timeout plus 30 seconds.

Every `agent()` in a bot-saved script must name that bot. An empty id, a dynamic id, or another bot's id is `Name your own bot in agent()`. A person can still put any bot on a graph. The host frames that step when it runs (below).

### Canvas and outline

Desktop wires are the graph. The terminal's outline is `outline.rs`. Source retargeting (`source.rs`) moves a step onto a node, Yes, No, or both (`*yes`, `*no`, `*both`). A draft trigger uses `*trigger`. Outputs and prompts are not sources. A condition does not grow a Yes/No source of its own, because composing the outline folds those into the following step. "Both branches" stays.
