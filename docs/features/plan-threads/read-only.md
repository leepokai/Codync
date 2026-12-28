---
description: Read when a plan thread is refused, changes something, or Plan shows as unavailable, and before you change its tools, its sandbox or the copy it works on.
---
# What holds a plan thread read only

## Contents

- [Tools](#tools)
- [Read-only enforcement](#read-only-enforcement)
- [What each agent gets](#what-each-agent-gets)

## Tools

On the `chat` server, by `ChatOf::Plan` (`work::thread_may`): a plan thread calls `IN_PLAN` and is refused the rest,
so anything added later is refused until listed. Its server lists every chat's tools, as its chat's does, since a plan thread is a fork of the chat ([append-only](../../architecture/prompt-format.md#append-only)).

| Tool | Plan thread | Elsewhere |
| --- | --- | --- |
| `save_plan {text, title?}` → `{version}` | Saves a new version and posts the `Plan saved` row; ends an open start card | Refused: "works only in a plan thread" |
| `propose_start_work {note?, parts?: [{title, brief, after?}]}` → `{proposed, version}` | Posts the start card for the latest version and returns at once; refused with no plan saved, or while a card is open; 2 to 6 parts, whose `after` may not go round in a loop | Refused |
| `request_decision` | Yes, its card in the plan thread | By that chat's own rules |
| `list_artifacts`, `dev_server_logs`, `list_dev_servers` | Yes (reads) | By that chat's own rules |
| everything else of `chat` | Refused: "isn't available in a plan thread: it reads and plans" | By that chat's own rules |
| `open_plan {title, brief, folder?}` → `{asked}` | Refused | The lead bot's own chat only (`--lead`); refused under a ceiling and past `PLAN_LIMIT` |

`memory`: reads only; `edit_memory` is refused in a plan thread. `computer` (when the bot's `computer` is on) lists every
tool, as the chat's does, and `screen::computer` refuses a plan thread the ones that don't only look (`looks_only`). `browser` (when the bot's
`browser` is on) refuses what doesn't only open and read pages (`browser::tools::only_looks`).
The other servers of the chat are listed too, since the session is a fork of the chat's: Codync's own refuse the call
(the scoped token's `Grant::allows`), and a connector's or a project's server never runs in the sandbox, only its listing
([in Codync's sandbox](../../architecture/prompt-format.md#append-only)). On another computer it may only read
(`remote_work::home`).

The plan thread is told (`plan::instructions`, in place of a thread's user line): it plans and doesn't do; the folder
is read only and commands that change anything are refused; the plan lives only in `save_plan` (never a file); save
early and again after each change; ask what it can't find out; when to call `propose_start_work`; that the working
thread is told the plan alone, so it must stand on its own.

## Read-only enforcement

**The OS sandbox alone holds a plan thread** ([why](../../archive/plan-threads.md#decided)): plan mode only where a working
sandbox exists, no fallback; and Codync never answers an agent's requests for it. Its agent runs under `PlanReadOnly`
([Codync sandbox](../codync-sandbox.md)): macOS Seatbelt; Windows MXC, with the host in the signed-in session; Linux bubblewrap, else Landlock from ABI 3 (Linux 6.2, which
stops read-only files being truncated; stock Ubuntu 24.04 refuses bubblewrap, so Landlock is its sandbox). The kernel
refuses every write outside temp folders and the agent's own state. It follows from `BotConfig::plan`, never from the
bot's mode, so the bot's approvals never loosen it.

Inside it the agent starts and works as its bot's does, in the bot's mode (never its read-only or `plan` mode; a bot
in Antigravity's Turbo plans in Turbo's stand-in, Auto, as the launch flag is never given to a plan thread:
`agent/bot/modes/pick.rs`), and its permission requests reach the user as any thread's do. A request from its work
outside a turn (a background subagent) is cancelled, as a thread's is where the bot's mode would ask.

**Where plan mode is unavailable** (`sandbox::unavailable_for`, `sandbox::Why`, checked in this order):

| `reason` | When |
| --- | --- |
| `agent` | The agent runs its tools outside its own process tree, in a shared daemon, hub or IDE the sandbox can't hold (`footprint::sandbox_gap`: Hermes, Cline, Devin, Amp, Junie, Cortex Code) |
| `computer` | The sandbox can't run here (`sandbox::support`): Windows with the host outside the signed-in session (a service, SSH), Linux with neither bubblewrap nor Landlock 3, a home folder inside a temporary folder, `CODYNC_SANDBOX=off`; also an agent whose sign-in may be in the keyring, where bubblewrap can't filter the session bus (`codync_sandbox::keyring_gap`) |
| `temp_folder` | The folder is inside a temporary folder and the sandbox can't hide the original from a copy (Linux Landlock, Windows MXC); a plan thread already on a copy is judged the same way, and one working in the temporary folder itself (opened in place by an older host) gets no turn on any computer, since the sandbox leaves temporary folders writable (`sandbox::Start::InPlace`, checked again as the agent starts) |
| `data_folder` | Windows: the folder is inside Codync's data folder (a bot's own folder), which MXC hides, so PowerShell can't work in it |
| `agent_folder` | The folder is inside one the agent writes (its `CODEX_HOME`, say, read from its saved launch variables: `footprint::FOLDER_VARS`) |

The host checks it when a plan thread opens (`plan_open_refused` `reason: unavailable`), before each of its turns
(an agent switched to, a thread from another computer, a sandbox gone: the turn doesn't start), when its agent is
switched (the model panel refuses it) and for its fallbacks (only agents it holds there are kept). Each refusal is
counted as `plan_unavailable` and the user reads `Plan mode isn't available here: <why>.` A bot's own chat carries
`planUnavailable: {reason, text}` for its agent in the folder a `/plan` opens in, so every client shows **Plan** as
unavailable with that text before the user picks it.

**A project inside a temporary folder** plans on a throwaway copy, held by the sandbox with the user's folder hidden
from the agent (`plan::copied_from`): `plan::copy`, under the cache folder's `codync-plan-copies`, or
`CODYNC_PLAN_COPIES`, which test hosts point into their own folder. A git folder with commits gets a clone of its own
(`--no-hardlinks`, its remote removed, so its refs, stash, config and objects aren't the user's; refused past 500 MB of
objects) checked out at `git stash create` (its uncommitted tracked changes included, untracked files not; run on a
copy of the user's index that keeps its time, so another git command holding `index.lock` there, such as the bot's
folder being saved, doesn't stop it), any other folder a plain copy without `node_modules`, `target`, `build`,
`.build` (at most 20,000 files and 500 MB). The agent is told the folder is a copy and names the user's. The working
thread runs in the user's folder. The copy is removed with the plan. A copy that can't be made refuses the plan thread
(`plan_open_refused` `reason: copy`). Its git commands drop inherited `GIT_*` variables (`git::blocking_command`), as
every host git call does.

## What each agent gets

Every agent the sandbox holds plans the same way; which agents were checked against the real agent, read from their
source or not checked at all is in [codync-sandbox](../codync-sandbox.md#host-integration) (**Which agents it holds**). The upstream
check's `plan` scenario allows every card a real agent raises and finds its write refused and its `save_plan` landed,
or, where plan mode is unavailable, the plan refused with the folder untouched (`tools/agent-upstream/scenarios.mjs`).
