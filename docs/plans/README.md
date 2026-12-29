---
description: Read to find a plan by how far it is, proposed, approved or being built.
---
# Plans

What is proposed, approved or being built. Built and dropped plans stand in the [archive](../archive/README.md). How to write one: [writing plans](../guides/writing-docs/plans.md).

<!-- plans: written by node tools/docs-plans.mjs --index -->

### Building

| Plan | Updated | When to read it |
|---|---|---|
| [Bot messaging limits](bot-messaging-limits.md) | 2026-12-29 | Read before you add or change a limit on bots messaging each other, or when you ask what a limit protects against. |
| [Browser sessions across computers](browser-sessions.md) | 2026-12-29 | Read before adding a Browser page that manages bot sessions across computers or sharing a private preview address with a bot. |
| [Codync Cloud](codync-cloud.md) | 2026-12-29 | Read before you decide something about Codync Cloud, or when you ask why cloud computers work as they do and what is still missing. |
| [codync-network and cloud assistants: what's left](codync-network-next.md) | 2026-12-29 | Read before you build what is left of the codync-network: our own relays, account networks, the roster cap or Windows. |
| [Android parity and acceptance](android-app.md) | 2026-12-28 | Read before you change the Android app's parity with the iPhone's, or check the app on a real phone. |
| [Cloud assistants on the network](cloud-assistant-addresses.md) | 2026-12-28 | Read when you ask why cloud assistants have an address, a mailbox and rows in the access table, or before you remove the old names kept for older apps (read_replies, setAssistants). |
| [Codync sandbox: plan](codync-sandbox.md) | 2026-12-28 | Read before you change what the Codync sandbox holds, build its part for outside sources, or decide one of its numbered questions (decided 1 to 15, D1 to D34). |
| [Computer use and remote screen, split](computer-use-split.md) | 2026-12-28 | Read when you ask why computer use and remote screen are two things, or why a screen permission sits where it does. How both work now is on their feature pages. |
| [Host handoff state: the database as the source of truth](host-handoff-state.md) | 2026-12-28 | Read before you move more of the host's memory into the database for a restart (ceilings, the network outbox, sign-ins), or when you ask why the handoff works from rows and stored actions. |
| [Idle stop and the prompt cache](idle-and-prompt-cache.md) | 2026-12-28 | Read before you change when an idle agent stops, or when you ask what a stop costs in prompt cache. |
| [Requests from other computers: what's left](network-request-trust.md) | 2026-12-28 | Read before you add protection to requests from other computers. What is left after the `auto` and `ask` levels. |
| [Optional sign-in](optional-sign-in.md) | 2026-12-28 | Read when you ask why an app or a computer may stay signed out, or before you turn on or remove the relay's account check (RELAY_NEEDS_ACCOUNT). |
| [Personal agent: daily and project work](personal-agent-experience.md) | 2026-12-28 | Read before you plan work on the roadmap's first milestone, the personal agent: intended behavior, order and acceptance. |
| [Cloud review and CI automation](review-and-ci-flow.md) | 2026-12-28 | Read before you add a review, a scanner or a deploy to CI, to see what is built, planned and decided against. |
| [Unified conversations](unified-conversations.md) | 2026-12-28 | Read before you work on what is left of unified conversations, or ask what was decided when talks between bots, threads and groups became one kind. |

### Approved

| Plan | Updated | When to read it |
|---|---|---|
| [Auto: picking the agent for each message](agent-auto-routing.md) | 2026-12-28 | Read before you build Auto, which picks the agent for each message, or ask how it was decided. |

### Proposed

| Plan | Updated | When to read it |
|---|---|---|
| [Cloud agent infra](cloud-agent-infra.md) | 2026-12-29 | Read before you work on roadmap track 4, cloud agents: its goal, open design questions and acceptance. |
| [Web client](web-client.md) | 2026-12-28 | Read before you build Codync in a browser, or change what the desktop renderer, the relay or the cloud would need for it. |
| [Windows remote screen](windows-remote-screen.md) | 2026-12-28 | Read before you build viewing and controlling a Windows computer from the phone. Not built. |

<!-- /plans -->

## Not in the new format yet

The plan still being built, converted when its work ends:

- [Other computers, and groups across them](remote-computers-and-groups.md): part A built, part B being built

The ones built or taken out, which go to the archive next:

- [Bots, projects and threads](bots-projects-threads.md), [event box](event-box.md), [plan threads](plan-threads.md)
- [Thread lifecycle and mailbox](thread-lifecycle-and-mailbox.md), [trust domains](trust-domains.md), [agent sessions](agent-sessions.md)
- [Warm patch and rebase](cold-rebase.md), [harness memory](harness-memory.md), [error tracking detail](error-tracking-detail.md)
- [Require sign-in](require-sign-in.md), changed by [optional sign-in](optional-sign-in.md)
- [Voice calls owned by the host](voice-architecture.md), which replaced [call transcripts](voice-call-transcripts.md)
- [Roster sections](roster-sections.md), [learning from DeepSeek's Super-agent](superagent-lessons.md)
- [Codync Cloud's providers](codync-cloud-providers.md) and their [Boat trial log](codync-cloud-boat-trial.md)
- [CallKit](callkit.md), [reply threads](threads-for-teams.md): built, then removed
- [Codync Cloud updates](codync-cloud-updates.md): not adopted
