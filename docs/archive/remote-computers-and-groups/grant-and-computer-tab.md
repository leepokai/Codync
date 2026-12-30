---
description: Read when you ask how the grant on another computer was designed, who may give one, or what the Other computers rows of a bot were planned to show in each app.
---

# The grant, and where it is given

Part of the plan for [work on other computers, and groups across computers](../remote-computers-and-groups.md), as it was approved on 2026-12-19: "today" is that day, and line numbers are from commit `194c574b1`. What stands today is on [remote computers](../../features/remote-computers.md), which wins where this page differs.

## Contents

- [A.3 The grant on the remote computer](#a3-the-grant-on-the-remote-computer)
- [A.4 Choosing, in the bot's Computer tab](#a4-choosing-in-the-bots-computer-tab)

## A.3 The grant on the remote computer

Adding a computer to a network lets its bots *message* this computer's bots, each turn held to an access level
([access rules](../../features/codync-network.md#access-rules)). A remote call is not a turn: it acts as the remote
host's OS user with no agent in between, so no ceiling holds it. **Built in A1** (storage, `setRemoteGrants`, the
`grants` op, pruning, the activity list: [the grant](../../features/remote-computers.md#the-grant); the grant request, its
Allow and `grants approve`, and revoking that stops jobs come with A2): a grant of its own, kept on the remote,
per bot of another computer, **off by default**:

| Grant | Allows | Implies |
|---|---|---|
| `files` | `remote_read/write/edit/glob/grep/copy` inside the granted folders | — |
| `shell` | `remote_bash`, `remote_job` with the granted folders as the working directory | files |
| `screen` | the remote's computer use ([A.5](on-the-other-computer.md#a5-computer-use-on-the-remote)) | — (separate: a screen grant gives no files, files no screen) |

- A grant is `{network, bot: "lead@laptop" | "*@laptop", folders: [path], files, shell, screen}` kept by the
  remote host (kv `remote_grants`). It names **a bot** on another computer (the user turns it on in that bot's
  Computer tab, [A.4](#a4-choosing-in-the-bots-computer-tab)). The remote checks the computer from the connection and
  takes the bot's name from the calling host: a grant to one bot holds against that host's other bots only as far as
  that host is honest, which the switch's explanation says.
- **Who may grant**: only someone the remote already trusts with all of itself, never the home host on its own (it
  can't grant itself access). Proposed: the user's device sets it on the remote directly (`setRemoteGrants`) when that
  device reaches the remote too: a phone paired to it (Use already includes running its bots in Bypass, so this adds
  no power the phone lacks), the remote's own desktop app or terminal UI, or the home desktop app through its SSH
  tunnel to a managed computer ([connections](../../architecture/connections.md#relationships)). A device that doesn't
  reach the remote sends a **grant request** instead, through the home host to the remote as a call, which waits for
  Allow on the remote (a card on its devices, the terminal UI's notice, or `codync-host network grants approve`).
  Never from a bot or an app's token. Network membership stays loopback-only. Revoking works from any of these places
  and also from the home side (a bot may always give up access), and takes effect at once. **Decision 2**.
- Folders are resolved on the remote (symlinks followed, `..` refused) and every file op must stay inside one. Codync's
  data folder (`~/.codync`), the network keys and the remote's credentials (the sandbox's hidden list,
  `host/src/sandbox/`) are never inside, whatever folder is granted.
- `shell` is code execution as that user: the Shell toggle says so in those words. The granted folders bound the
  shell only with the sandbox ([A.6](on-the-other-computer.md#a6-isolation-on-the-remote)).
- A computer removed from the network loses its grants. Revoking stops its running jobs.
- The remote logs what each grant was used for (`remoteActivity`: time, bot, op, path or command, outcome), kept 30
  days, shown from the bot's row (A.4), so the user sees what was done there.

## A.4 Choosing, in the bot's Computer tab

**Decided** (2026-12-19): the UI is **bot-centric**. Every bot's details already have a **Computer** tab (its
computer's name and connection, a picture of its screen, the Use the computer switch:
[the bot details' Computer tab](../../features/remote-screen.md#the-bot-details-computer-tab)). Remote computers go there,
under the bot's own computer: **Other computers**, the computers this bot could use, each with a switch that turns it
on for this bot. No per-computer screen lists bots.

A row, one per computer in the bot's computer's networks whose host can serve remote work:

```
Other computers
 [badge] vps            Online             (switch: on)
         Files  ✓   Shell  ✓   Use the computer  –      (three toggles; Use the computer only where vps can)
         Folders: /srv/app, /srv/tools        Add folder
         Now: npm run dev (job, 2 h) · Stop
 [badge] studio-mac     Away since 09:12   (switch: off)
 [badge] desk           Codync on desk is too old for this
```

- **The switch** turns the computer on for this bot with Files on and the folders the user picks (a folder picker on
  that computer, `remoteBrowse`). Off revokes every grant this bot has there and stops its jobs and its hold on that
  screen. Turning on, or raising a toggle, sets the grant on the remote (A.3): at once when this device reaches that
  computer, otherwise it reads "Waiting for Allow on vps" until someone allows it there.
- **The toggles** are the grant: Files, Shell (turns Files on; its help says "runs commands on vps as its user"),
  Use the computer ("sees and controls vps's screen"; enabled only while the remote reports `computerUse`, else
  disabled with "Set up Computer access on vps first", A.5). Each
  explains what it gives in a line under it, as the local Use the computer switch does.
- **Now** lists what this bot is running there (background jobs, "using the screen"), each with Stop, read from the
  remote with a `jobs` op; **Activity** opens the remote's activity list for this bot (A.3).
- **States**: loading (the shared spinner), away (the row stays, toggles read-only, "Away since …"), no network (the
  section says "Add this computer to a network to let its bots work on other computers" and links to the Network
  page), the remote too old (row disabled with the reason), refused (the reason the remote gave).
- **Projects and threads**: with at least one computer on, a project's folder and a new thread's folder may be on it:
  the folder pickers (desktop `ThreadStart.tsx`, iPhone `FolderPicker`, Android's folder picker, the TUI's) get a
  computer row above the folders, listing the bot's own computer first, then the computers on for this bot. A thread
  or `add_task` with `folder` on another computer gets it as its remote folder and still works in the bot's folder at
  home; a worktree for it is made **by the remote host** (a `worktree` op: `git worktree add` beside the repository
  there), and removed by it when the thread ends ([work](../../features/work.md)).

**Data and API** (host owns the logic): the bot's computers are the grants themselves, read from each remote, so
nothing on the home host can drift from what the remote allows. The home host keeps only a cache for listing offline
computers. Methods on the home host: `botComputers {botId}` (the rows above: each computer, online, grants, folders,
running work, `computerUse`, whether it can serve remote work), `setBotComputer {botId, computer, on, files?, shell?,
screen?, folders?}` (sends the grant request when the device can't set it on the remote directly),
`stopRemoteWork {botId, computer, id}`, `remoteBrowse {botId, computer, path}`. On the remote: `setRemoteGrants`,
`remoteGrants` and `remoteActivity` (A.3). A `botComputers` event tells open clients when a row changes.

**Clients** (every one in the same change, [AGENTS.md](../../../AGENTS.md#cross-platform-ui-changes)):

| Client | Where |
|---|---|
| Desktop (macOS, Linux, Windows) | the Computer tab of the bot inspector (`views/chat/ComputerTab.tsx`), and the bot editor beside Use the computer (`views/bots/BotEditorView.tsx`) |
| iPhone | `BotComputerPage.swift` in bot details (`BotDetailsView.swift`), with the shared controls (`ToggleStyle.codync`, `CardSection`) |
| Android | `BotComputerTab.kt`, with the `design` module's controls |
| Terminal UI | the bot's Computer page (`host/src/tui/sheets/computer_view.rs`): the rows as a list, Space toggles the selected switch, `f` / `s` / `u` toggle Files, Shell, Use the computer, `a` adds a folder |

**The Allow card on the remote** (a grant request from a device that doesn't reach it): "Lead on laptop asks to use
vps: Files, Shell in /srv/app", with Allow and Decline, and what each toggle gives in a line under it. It is a card in
the chat of the remote's lead bot, like a pairing request on each client: the iPhone and Android's system
confirmation (`.confirmation` / `ConfirmationDialog`) from the card, the desktop's `Dialog`, the terminal UI's notice
(`a` allow, `d` decline); with no device open it waits up to a day, then the home row reads "Not allowed".

A tool row in a chat that ran on another computer shows the computer (`vps`) beside its name on every client. The
website's pictures of the Computer tab (`web/app/components/`, `web/public/screens/`) and the manual (the computer
use page and a new section on other computers) change with them.
