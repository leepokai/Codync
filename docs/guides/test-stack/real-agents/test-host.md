---
description: Read when a test runs a real agent, to know which of the user's servers, tools and files it can reach.
---
# What a real agent on a test host reaches

A sandbox, like every development host on data of its own, starts the agents installed on this computer on their real logins. It leaves the agent's own MCP servers out: the ones in its config files, its plugins' and its account's connectors ([worktree sandboxes](../../dev-app.md#worktree-sandboxes)). Each goes by the agent's own switch for one run, and no file of the user's changes (`host/crates/agent/src/own_servers.rs` names each switch and its official page):

| Agent | Its own servers on a test host |
|---|---|
| Claude Code, Codex | none |
| OpenCode, Kilo | none of the ones in their config files; one that OpenCode gets from an organization's config stays |
| oh-my-pi | none, unless its own `mcp.acpServers` names some: over ACP it starts only the ones it is sent |
| GitHub Copilot | a plugin's; its built-in and configured ones are left out |
| Grok | the ones in its own `config.toml`; those it takes from Claude Code's and Cursor's files are left out |
| Mistral Vibe | the ones in its own `config.toml`; its account's connectors are left out |
| Cursor, Antigravity, Hermes Agent, pi | all: none has a switch that keeps the ones Codync sends |

Of these, only Claude Code, Codex and GitHub Copilot were checked in a session on the real CLI ([how each row was checked](../../../features/codync-agent.md#the-agents-own-mcp-servers)). The agents not in the table weren't looked at, and a bot on a custom command starts whatever that command does: count on those to have all of theirs. So a test that needs a real agent at work takes Claude Code or Codex, and any other test a [stand-in](../stand-ins.md).

On every agent some things stay the user's, since it runs as them: the command-line tools they are signed in to (`gh`, `gcloud`), their skills, and the files in their home folder. An agent also goes on writing its own files there: a real Codex can note the folder a test works in as trusted in its `config.toml`, and that entry stays when the folder goes.

Some starts leave the agent's own servers on. They give it nothing to do, so no model runs and no tool is called:

- The checks of a sign-in, a model list and usage limits. A chat opened in the desktop app asks for its agent's model list, which the host reads when it has kept none or an old one (10 minutes), from the installed CLI even when the bot runs a command of its own under that agent's name.
- The *MCP servers* card in Extensions ([the servers a login brings](../../../features/login-profiles.md#the-mcp-servers-a-login-brings-agentmcp)): it lists what the login has, not what a bot on a test host gets.
- A new Codex session, once it answers: the host starts the installed Codex to file it in the *Codync* section of the user's own Codex app. A bot on a scripted Codex does this too, and Codex refuses it, having no such session.

`CODYNC_AGENT_CHECKS=off npm run dev -- --cdp` stops all of these but a model list an app asks for. `CODYNC_USER_MCP_SERVERS=on` keeps an agent's own servers, for a test about them.
