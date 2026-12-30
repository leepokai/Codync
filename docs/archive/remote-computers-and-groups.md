---
description: Read when you ask why a bot works on another computer through tools and a grant, why a group with bots of several computers keeps one copy, or which other ways were turned down.
status: built
updated: 2026-12-31
---

# Working on other computers, and groups across computers

**Now:** [remote computers](../features/remote-computers.md) and [groups across computers](../features/groups-across-computers.md), with [files in such a group](../features/group-files.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [The design](#the-design)

## Goal

Two things, each built whole:

- **Remote computers** (A): a bot works in a folder, a shell and on the screen of another of the user's computers without moving there. Its agent, sign-ins, memory and skills stay on its own computer, and the other one needs only the Codync host.
- **Groups across computers** (B): a group has bots of several of the user's computers, and a bot of another one is tagged, works on its own computer and answers in the group (#230, #716).

Reached when both work from the desktop, iPhone, Android and the terminal UI, and nothing on a computer is opened to another one's bots before that computer allowed it.

## Decided

Remote computers. The numbers in brackets are those of the questions the plan was approved with:

- 2026-12-19: The bot and its agent stay on their own computer, and Codync adds one MCP server, `remote`. Why: every agent that takes Codync's servers gets it, with nothing to install or sign in to there. The other ways are in [what the bot gets](remote-computers-and-groups/tools-and-calls.md#a1-what-the-bot-gets).
- 2026-12-19: The agent keeps its own tools beside the remote ones. Why: agents differ in whether they can turn theirs off, and without them the bot would lose its own computer. Replaces an earlier choice to turn them off.
- 2026-12-19: Every remote tool takes the `computer` it is for. Why: a bot can have several.
- 2026-12-19: Tools and their descriptions never change with a grant, and news about computers only comes at the start of the next turn. Why: computers are turned on and off in the middle of a session, and a changed list would throw the prompt cache away.
- 2026-12-19: Mixing up the two computers is met with names and guidance (`vps:/srv/app`), not by blocking the agent's own tools. Why: [guide agents, don't fence them](../architecture/overview.md#guide-agents-dont-fence-them).
- 2026-12-19: (1) codync-network carries calls beside letters, for tools only. Why: a tool call has to wait for its result, and a file or a screenshot is bigger than a letter. Goes back on "letters, not calls" for this one purpose; groups use them too since 2026-12-28.
- 2026-12-19: (2) A grant is off by default, for one bot, and set on the computer it opens: by any device that reaches it, a paired phone included, or by Allow there on a request. Why: a computer must not give itself access to another one.
- 2026-12-19: (3) Three switches: files, shell (which includes files), and the screen by itself. Why: each gives something else, and the screen is the strongest.
- 2026-12-19: (4) Commands there always run in that computer's sandbox where it has one. Why: a grant for a shell is code execution as that user. Changed on 2026-12-20 (#1346): on by default, with a switch for each grant, as a project whose commands need what the sandbox hides had no way to work there.
- 2026-12-19: (5) `type_login` isn't offered on another computer's screen. Why: saved passwords stay on the computer that has them.
- 2026-12-19: (6) A remote folder's `.mcp.json` is never run. Why: the host would start whatever a folder names.
- 2026-12-19: (7) A dev server's port there isn't forwarded. Why: not recorded.
- 2026-12-19: The switches are on the bot's Computer page, not on a page for each computer. Why: not recorded.
- 2026-12-19: (10) The other computer has no page of grants: its Allow cards and its list of what was done are enough. Why: not recorded.
- 2026-12-19: The switch for the screen works only once that computer's own computer access is set up, and says what is missing until then. Why: hidden, the user wouldn't know what to do.
- 2026-12-26: A cloud computer's bot gets access only after the user confirmed a reminder of who runs that computer (#1671). Why: its provider can run code there, so a grant to it is a grant to them.

Groups across computers:

- 2026-12-19: The computer a group is made on owns it, keeps the messages and runs whose turn it is. Any computer can make one. Why: one side has to decide who is next, and none of the user's computers is the main one.
- 2026-12-19: (12) One copy of the messages, on the owner, and the others read through it. Why: copies on each computer would have to be kept the same. The price, accepted: the others can't read the group while the owner is away. First planned as a view of its own on each member's computer, then as full copies; both given up the same day.
- 2026-12-19: (11) Only the user's own computers, in one Codync account and one network. Why: computers in no account can't show that they belong to the same user.
- 2026-12-19: A computer is asked once for each group and bot, and the approvals of a turn stay on the computer where the agent runs. Why: only that computer's user can say what happens there.
- 2026-12-19: (8) A group's turns don't count against the limit on letters between two bots, but against the group's own limits and 60 turns an hour for each group. Why: a lively group would use up the letters' limit within a round or two.
- 2026-12-19: (9) Groups are built after [conversations](../features/conversations.md). Why: those rewrote how a group takes turns.
- 2026-12-19: What is written while the owner is away waits on the computer it was written on, where the user can take it back. Why: with one copy there is nowhere else to put it.
- 2026-12-28: The design was brought in line with how groups answer since conversations. Why: rounds had replaced what the first plan built on; point by point in [what changed since the first plan](remote-computers-and-groups/groups.md#what-changed-since-the-first-plan).
- 2026-12-31: Apps before 2.67.0 have to update. Why: they would list a group of another computer as an ordinary one and keep its messages on the device ([floor history](../reference/compatibility.md#floor-history)). Replaces the plan's "no `minApp` raise".

## Parts

| Part | State | Pull request |
|---|---|---|
| A: calls on the network, grants and the list of what was done | built | #1301 |
| A: the `remote` tools, jobs, threads in a folder there, asking for a grant | built | #1304 |
| A: another computer's screen | built | #1334 |
| A: *Other computers* in every app | built | #1341 |
| A: the switch of a grant's sandbox | built | #1346 |
| B: which computers are the user's own | built | #1727 |
| B: the member's computer: joining, the row, turns | built | #1746 |
| B: the owner: other computers' bots in the rounds | built | #1756 |
| B: reading on a member's computer | built | #1785 |
| B: writing from a member's computer | built | #1810 |
| B: files and pictures, both ways | built | #1833 |
| B: desktop and terminal UI | built | #1841 |
| B: iPhone and Android | built | #1852 |
| B: turned on, with the manual and the site | built | #1872 |

## Open decisions

None.

## Not doing

- Moving or copying a bot to the other computer: its instructions, memory and skills would drift apart.
- Starting the agent on the other computer: it would have to be installed and signed in on each one.
- SSH from one computer's host to another's: the network is the only link between hosts.
- Groups with other people's computers.
- Saved logins, a folder's MCP servers and dev server ports across computers: see 5, 6 and 7 above.

## The design

As approved on 2026-12-19. The feature pages win where they differ:

- [The tools, and how their calls travel](remote-computers-and-groups/tools-and-calls.md) (A.1, A.2), with what each word means
- [The grant, and where it is given](remote-computers-and-groups/grant-and-computer-tab.md) (A.3, A.4)
- [What runs on the other computer](remote-computers-and-groups/on-the-other-computer.md) (A.5 to A.12): the screen, isolation, instruction files, long commands, permissions, security, analytics
- [Groups across computers: the first plan](remote-computers-and-groups/groups.md)
