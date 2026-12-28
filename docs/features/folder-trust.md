---
description: Read before you change how Codync trusts a folder for an agent, or when an agent refuses to work in one.
---

# Folder trust

Some agents refuse to work in a folder their user never trusted, and start there only with an official flag for it.
Cursor's `cursor-agent acp` does since 2026.12 ([cursor.md](../upstream-agents/cursor.md)): it answers `session/new`
with "Workspace Trust Required: <folder> is not trusted … start the ACP server with --trust". The guard keeps a strange
folder's own `.cursor` config (its MCP servers, rules) from loading without the user's consent, so Codync keeps it and
moves the consent onto a card. It never trusts a folder for the user, and uses only the agent's own flag.

## How it works

- **The refusal is typed** in the agent crate: `codync_agent::trust` holds each agent's flag (`cursor`: `--trust`) and
  reads its refusal into `acp::FailureKind::FolderUntrusted` (`trust::typed` on every session request's error,
  `host/src/agent/bot/session.rs`). Clients never match the agent's words.
- **The card.** A turn refused this way posts a card where the user is (`market::folder_trust`, beside the sign-in
  card in `market::agent_sign_in`; a background thread's in its bot's chat, marked as its task's): a `notice` whose
  `connectionRequest` is `{kind: "folderTrust", status, title: <agent name>, botId, backend, folder, entryIds}`, its
  `text` "Cursor wants to trust <folder>. Trusting it lets that folder's .cursor settings (MCP servers, rules) load."
  It holds the turn's messages, has no time limit (the 24-hour expiry of connector requests skips it) and counts as
  waiting on the user. One card per bot, agent, folder and thread; later refused messages join it. No other agent
  of the bot's chain takes the turn meanwhile (`fallback::reason::of` gives no reason for it).
- **A thread's task waits** on its card, as on a sign-in card (`Held::FolderTrust`): it reads needing the user with
  "Needs you to trust this folder for Cursor", a needs-you alert goes to the bot's chat, and the thread's transcript
  gets "Asked in the chat to trust this folder for Cursor.".
- **Trust** (`answerFolderTrust {entryId, trust: true}` → `{entry}`): the host records the consent, completes every
  card waiting on that agent and folder (`status: ready`) and sends their messages again. The actor sees the folder
  trusted and an agent process started without the flag, stops it, and starts it again with `--trust`
  (`Actor::ensure_session`; `Conn::trusted`). A command the user set for the bot never gets the flag, so it gets no
  card either (Trust couldn't help it): its turn fails with Cursor's own words, which say to add `--trust` to it.
- **Not now** (`trust: false`): the card reads declined (`status: declined`), nothing is recorded, and the bot stops
  with the reason ("Cursor didn't start: you didn't trust this folder for it. Your next message asks again.", status
  `failed`); a thread's task ends with it. The next message is refused again and gets a new card.

## Which folder counts

The consent is kept per agent and folder (`agent::folder_trust`, kv `folder_trust.<agent>`, real paths).

- A bot's own folder or a project counts as itself.
- **A thread's Codync worktree counts as its project**: the worktree is a checkout of the repository the user
  trusted, made by Codync, so a project trusted once covers its threads' worktrees. Its project is the folder the
  host made the worktree of, saved with it in the thread's task (`Worktree::source`, read by
  `chat::work::worktree_project`), never the bot's default project now nor the worktree's `.git` file, which is folder
  content. A worktree saved before 2.65.0 has no source and counts as itself. The card names the project.
- **Codync's own folders need no card**: the agents' probe folder (`<data>/probe`: model lists, sign-in and usage
  checks) and the background jobs' folder (`<data>/background`). Codync makes them for itself and keeps no one's files
  there, so there is no folder config to guard; a probe gets the flag as it starts (`folder_trust::codync_owned`).

## Clients

Every client draws the card from `connectionRequest`: the agent's icon, its full text, **Trust** and **Not now**
while pending, then **Trusted** or **Not trusted**: iOS `CodyncUI/Marketplace/ConnectionRequestCard.swift` +
`FolderTrustActions.swift`, Android `ConnectionRequestCard.kt` + `FolderTrustButtons.kt`, desktop
`views/marketplace/FolderTrustCard.tsx`, the terminal UI `host/src/tui/app/folder_trust.rs` (`y` trusts, `n` Not now,
while a card is open in the selected chat). An app from before 2.65.0 shows it as a connector request whose Connect
button the host refuses ("Update the app to answer this card"); its text still says what it asks.

## Analytics

`folder_trust_asked`, `folder_trust_granted` and `folder_trust_declined` (`agent`, `place`: `chat` or `thread`), and
the refused turn's `turn_finished` `error` `folder_untrusted`. The *Bug fixes* dashboard's "Fixed in 2.65.0: Cursor
refused every untrusted folder" follows `folder_trust_asked`.
