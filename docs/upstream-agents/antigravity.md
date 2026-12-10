# Antigravity

Rules: [README](README.md).

Codync runs the installed `agy` CLI's own server (`agy acp`, 1.5.5 or later) first, and the ACP registry build
(`antigravity-acp`, a Python `.par`) when `agy` is missing, older than 1.5.5, can't serve the login or doesn't start
([which server](#which-server)). Rows name the server they were seen on.

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Not a defect: Codync's MCP tools sit behind Antigravity's own `call_mcp_tool`, not in the model's tool list by name (the registry build, and `agy acp` in the version CI installs; `agy` 1.5.16 lists them by name), so the upstream check's `mcp` scenario (which calls `read_memory` by name or through some agents' own ways to their MCP tools, not this one yet) doesn't check the MCP path on Antigravity | none | none: its design | The upstream check calls MCP tools through `call_mcp_tool` (drop the `known` entry in `tools/agent-upstream/accepted.json` then) |
| `agy >= 1.5.25` requires `toolSummary` on every tool call, including MCP tools, and needs `modelProvider: "gemini"` to use `GEMINI_API_KEY` with `GOOGLE_GEMINI_BASE_URL` | `tools/agent-upstream/agents.mjs` sets `modelProvider: "gemini"`; `tools/agent-upstream/model.mjs` passes `toolSummary` whenever the tool's schema offers it | Not reported yet: seen in the upstream check 2026-12-08 | It accepts a call without `toolSummary` and reads the Gemini key without `modelProvider` |
| Signed out, it starts its browser sign-in as soon as a session opens, so a usage reading would open a browser at every poll | `host/crates/agent/src/usage/acp_read.rs`: started with `BROWSER=true`, which its Python honors. Windows has no such command, so `host/crates/agent/src/usage/antigravity.rs` needs a saved login file first | No issue opened yet: this only surfaced reading usage | `session/new` doesn't start a sign-in |
| Each new session leaves a conversation database behind, about 400 KB | `host/crates/agent/src/usage/acp_read.rs`: readings share one session, resumed each time (`usage.session.<id>` in the kv) | No issue opened yet: keeping sessions may be intended | A session with no turn leaves nothing behind |
| On Windows its server (`agy_acp_server.exe`, a `PyInstaller` onefile) ignores its closed stdin (still running 15 s later), and ended together with its launcher it leaves the launcher's ~131 MB `_MEI*` folder in `%TEMP%`. Every stop did, about every five minutes with the usage reading ([#399](https://github.com/leepokai/Codync/issues/399)) | `host/crates/agent/src/process.rs`: once the grace period is over, a stop ends the tree from its leaves up and gives a process whose children have ended 3 s to finish (`PARENT_GRACE`), so the launcher removes its folder. Not covered: a forced stop still leaves it (the Windows service stop's `taskkill /F /T`, which app updates and **Restart host** run, signing out, a host crash), and nothing removes folders left before; the manual says how (`web/content/docs/agents.mdx`) | No issue opened yet: needs a report from someone who can reproduce it on Windows | It exits on its closed stdin. The unwinding stays: it is how every tree stops |
| On macOS with a system SOCKS proxy (Clash, Surge and the like turn it on) and no `*_proxy` variable, which is how a host started by launchd runs, every session fails: "Internal error (connecting through a SOCKS proxy requires python-socks)". Its Python SDK opens `ws://localhost:<port>/` to its harness with `websockets`, which takes the system proxy from `urllib` (SOCKS first) and needs `python-socks` for it. Its own fix in 1.5.2 adds loopback to `no_proxy` only when a `*_proxy` variable is set, and urllib's macOS bypass check compares `localhost:<port>` with the bypass list, so a `localhost` entry there doesn't help | `host/crates/agent/src/proxy.rs`: every agent starts with loopback in `no_proxy`, and on macOS without proxy variables with the system's HTTP and HTTPS proxies and bypass list as variables, so its traffic out still goes through the proxy | Not reported yet | Its SDK connects to the harness with `proxy=None`. The variables stay: they are how agents get the system proxy |
| One MCP server that fails to start (a stdio server whose command isn't installed, like a connector run through `docker` on a computer without Docker) stops every turn: each prompt is answered only with "The MCP server '<name>' failed to initialize: … Fix the MCP server, or remove it from your configuration and start a new session, to continue." (1.5.2, seen 2026-12-01 with the GitHub connector's OCI install). Claude Code starts without that server | Connectors: a session leaves out (`host/src/market/unavailable.rs`) a local connector whose command isn't on the computer, and `host/src/mcp/local.rs` answers with no tools when the command can't start or ends before it answers (Docker's daemon not running, #713); either way the chat says why. Not covered: a project `.mcp.json` server | Not reported yet | It skips a server that fails to start and runs the turn with the rest |
| On some computers a Stop goes unanswered until the host's 15 s `CANCEL_GRACE` kill: in production (30 days to 2026-12-08) 41 of 394 stopped turns, 40 of them on two computers (a Windows one, 29 of 48; a Linux one, 11 of 21), and mostly turns that had run for over ten minutes. Not reproduced: against a scripted model it answers `session/cancel` at once on macOS while it streams, thinks, waits on a card, runs a command (one ignoring SIGTERM or leaving a detached child too), waits on a background command or runs a subagent (1.5.2) | none: the host kills the agent after 15 s and reopens its session on the next turn. `stop_forced` now says what the turn was doing (`tool`, `streaming`, `silent_secs`) | Not reported: no reproduction yet | `stop_forced` stays at zero for it |
| `agy acp` ignores `GEMINI_HOME` and reads its folder only from `--gemini-dir` (the registry build honors the variable), so a login profile's or the user's own `GEMINI_HOME` would be ignored | `host/crates/agent/src/backends/antigravity.rs` (`prepare`): `--gemini-dir` is passed whenever `GEMINI_HOME` is set, in the launch environment or else in the host's | Not reported yet | It honors `GEMINI_HOME` |
| `agy` can't read the registry build's sign-in (`antigravity-acp/acp_token.json`, `acp_business_token.json`): a login signed in through the registry build is signed out on `agy` (`session/list` answers "Authentication required", agy 1.5.16) | `backends/antigravity.rs`: a login profile holding only the registry build's token skips `agy` (`prepare`); for the default login, whose `agy` sign-in is in the Keychain, a started `agy` is asked `session/list` and, signed out, the registry build is tried next (`check_started`). Either login counts as signed in (`accounts/agents.rs`, `SignedIn::Files`) | Not reported yet | `agy` reads the registry build's token, or the registry build is gone |
| `agy acp` (1.5.16) has no `/usage` command | `host/crates/agent/src/usage/antigravity.rs`: the ACP usage reading runs on the registry build (`antigravity-acp`) when it is already downloaded; otherwise only a running Antigravity app reports usage, so an `agy` user's reading downloads nothing | Not reported yet | `agy acp` answers `/usage` |
| `agy acp` (1.5.16) under the [upstream check](../guides/test-stack.md#upstream-agents): in `stop-subagent` the subagent's command never runs, so there is nothing to stop, and in `stop-early` a Stop sent right after the prompt is sometimes ignored until the host's 15 s `CANCEL_GRACE` kill. Both pass on the registry build | none: the host's kill ends the turn | Not reported yet | Both scenarios pass on `agy` (drop the `agy` entry's `known` rows in `tools/agent-upstream/accepted.json`) |
| A `run_command` call ends `completed` with no output (1.5.2, seen by the [upstream check](../guides/test-stack.md#upstream-agents) on 2026-11-24) | none: Antigravity's command cards show no output | Not reported yet | The call's `content` carries the command's output |
| A quota stop is `stopReason: refusal` plus the notice `Usage Limit Reached` streamed as ordinary text, and no error object (seen 2026-11-27) | `host/crates/agent/src/acp/refusal.rs`: a refusal whose text opens with that notice (or the other quota phrases) becomes `usage_limit_exceeded`. A content refusal that only mentions the words stays a refusal. `host/src/agent/bot/mod.rs` applies queued text before that check | No issue opened yet | It returns a usage-limit error object instead of a refusal |
| A command's permission request carries the command in `rawInput.CommandLine`, not ACP's usual `rawInput.command` (antigravity-acp 1.5.2, 2026-12-05) | `host/crates/agent/src/acp/request.rs` (`Permission::parse`) reads `CommandLine` when `command` is missing, so a plan thread's gate can check it | No issue opened yet | It sends `rawInput.command` |
| `agy acp` lists no mode that approves everything (`--dangerously-skip-permissions` is a launch flag only, and the registry server build has no such flag; `auto` is listed since 1.5.x, 2026-12-09) | `host/crates/agent/src/modes.rs`: Bypass permissions is offered as its Auto mode and the host approves every request (`approves_requests`) | Not reported yet | It lists a mode that approves every tool call |

## Which server

`backends::launch_candidates_async("antigravity")` (`host/crates/agent/src/backends.rs`) lists `agy acp` when `agy`
is on the search path or in `~/.local/bin` and `agy --version` says 1.5.5 or later (checked with a 5 s deadline and
cached), then the registry build where the registry has one for this platform. An older `agy` still counts as
installed and runs on the registry build. The command is `agy acp [--gemini-dir <dir>] --app-data-dir
antigravity-acp`, so its ACP state stays apart from the terminal CLI's, and every Antigravity process gets
`AGY_CLI_DISABLE_AUTO_UPDATE=true`. A started `agy` must answer `initialize` as `Antigravity ACP Server`, protocol 1,
with `load`, `resume` and `list` (`antigravity::ready`), or the registry build is tried. Sign-in checks and model
lists keep the registry build behind `agy` too (`backends::checks_fall_back`). Which one started, and why not `agy`,
is the `agent_server_started` event ([analytics events](../reference/analytics-events.md)).

Not defects, but handled here:

- `agy acp` advertises both `session/load` and `session/resume`; Codync reopens its sessions with `resume`
  (`acp/capabilities.rs` `reopen`, by its `agentInfo.name`), the registry build's with `load`, as other agents.
- Before every start, a saved auth state naming `gemini-api-key` (`antigravity-acp/acp-auth-state.json` or
  `antigravity-acp/cache/acp-auth-state.json` in the login's folder) is removed (`clear_stale_auth_state`); its tokens
  stay.
- `agy` requires a `toolSummary` argument on every tool call, Codync's MCP tools included (a call without one fails
  with "missing property 'toolSummary'"); the upstream check's scripted model fills it, and `toolAction` where a
  tool has it (`tools/agent-upstream/model.mjs`).
- `agy` 1.5.28 discards a response whose finish reason isn't one of Gemini's ("unspecified provider stop reason",
  until its retries run out), and aimock ends a tool call with `FUNCTION_CALL`; the upstream check ends Antigravity's
  tool calls with `STOP` (`tools/agent-upstream/check.mjs`).

## Fork

Checked 2026-11-15 for threads ([spikes](../archive/background-tasks-plan-2026-11-15.md#spikes)). `initialize` advertises no `sessionCapabilities.fork` (antigravity-acp 1.4.3, the build on this computer; the registry has 1.5.0; it has `list`, `resume`). `session/fork` answers an empty result (`{}`, no `sessionId`) rather than an error, so the capability is the only thing to go by, so a thread starts from a brief. Not a defect: the capability is optional.

## Read only (plan threads)

Checked 2026-12-05 with antigravity-acp 1.5.2 (`hold: gate`): no read-only mode, but its default mode asks before every
tool call, `ls` included; options `allow`, `allow_always`, `deny`. The host's gate answers each one.
