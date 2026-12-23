---
description: Read when turn, call, deny, mcp, resume or a stop scenario of agent-upstream fails.
---
# Scenarios every agent runs

Every agent runs:

| Scenario | Passes when |
| --- | --- |
| `turn` | `printf beta > notes.txt` through the agent's own shell tool: the tool call is in the transcript, its permission card was answered, the file reads `beta`, and the reply came after the command's result reached the model |
| `call` | two replies on a voice call in Speech mode, streamed in pieces: both stay the call's, so neither shows in the chat |
| `deny` | the card refused: the file still reads `alpha` and the turn ends |
| `stop-tool` | Stop while the approved command (two minutes of `perl`) runs: the command ends with the turn |
| `stop-asking` | Stop while the command's permission card waits for the user |
| `stop-thinking` | Stop while the model's request is out and nothing has come back yet (25 s before its first chunk) |
| `stop-stream` | Stop while the model streams a long answer (aimock's per-chunk `latency`) |
| `stop-early` | Stop right after the message, before the agent may have read it |
| `mcp` | the model reads the bot's MEMORY.md with `read_memory` (Codync's own MCP server) and gets its content back, shown as Codync's own tool: by name where the agent lists it, else through the agent's own way to its MCP tools (OpenCode's Code Mode `execute`, Hermes's `tool_search` / `tool_call`, oh-my-pi's `xd://` devices or `eval` session tools; Grok's `use_tool` and Antigravity's `call_mcp_tool` aren't followed yet) |
| `resume` | after the host restarts, the agent's next request still holds the earlier turn: its session was loaded again, not started over |

A Stop passes when the turn ends `cancelled` within 8 s (past it, the host's 15 s `CANCEL_GRACE` kill ended it, not the agent), the bot is idle, and its next turn answers. Every check also fails when an agent process outlives the stopped host, at the end or at `resume`'s restart.
