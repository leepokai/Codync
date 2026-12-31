---
description: Read before you decide, build or change something the sandbox leaves open, or when code or a page names one of D1 to D34.
---

# Codync sandbox: D1 to D34

Every question of [the plan](../codync-sandbox.md) with its options, and what became of it. The ones still open stand in short in [its list](../codync-sandbox.md#open-decisions).

Proposals awaiting the maintainer, each with its options and the recommendation. D2, D8 and D9 are now decided 11, 9 and
13; their numbers aren't reused. **Built as recommended** means the code follows the recommendation and the maintainer
hasn't decided it.

## Contents

- [The Bot Sandbox](#the-bot-sandbox)
- [Outside sources](#outside-sources)

## The Bot Sandbox

- **D1. Network choices.** Built as recommended (A), the maintainer can change it. (A, recommended) Open / Allowlist / Model only: "Model only" is Codync's form of Codex's
  network off (the agent reaches its model, its commands reach nothing). (B) Open / Allowlist only, an empty list being
  "model only". (C) On / off as in Codex, the allowlist under advanced: "off" would misname "model only".
- **D3. Linux with Landlock only.** Built as recommended (B), the maintainer can change it. (A) Allow the Bot Sandbox, marked partial with its gaps (Unix sockets, locks put
  back rather than blocked, the agent restarted each turn). (B, recommended) Files yes, partial; the allowlist not
  offered ("needs bubblewrap"), the restart cost shown beside the switch. (C) Only with bubblewrap, as Codex: the
  most honest, but stock Ubuntu 24.04's AppArmor refuses bubblewrap, so most new Ubuntu users couldn't use it; show
  `sudo apt install bubblewrap` and AppArmor's `bwrap-userns-restrict` profile, perhaps ship a checked `bwrap` as Codex
  does. A bot is used all day, writes and often runs in Bypass, so Landlock's gaps weigh more here than for plan
  threads.
- **D4. When the agent needs more.** v1 (settings only) built as recommended (A), the maintainer can change it. (A, recommended) v1: only in settings; v2: Codync's own `request_access` tool,
  a card "Allow Bot X to change ~/other-repo from now on?" that widens the setting and restarts the agent (domains
  apply at once): never "run once outside", and the user presses it, not Codync. (B) Settings only, always. (C) Run
  once outside, as Codex: not recommended, it contradicts [decided 6](decided.md) and restarts the whole tree outside.
- **D5. Codex and Antigravity modes inside.** Settled for a bot by decided 14: an agent whose mode turns its own sandbox
  on can't be in Codync's, so Codex runs inside in full access only and Antigravity in no mode that uses its terminal
  sandbox. No mode list had to change, and Codync keeps sending Codex `dangerFullAccess` there. Sending `externalSandbox`
  instead matters only once the network can be limited (3b), where it also tells Codex's commands so.
- **D6. The network when the sandbox is turned on.** Built as recommended (A), the maintainer can change it. (A, recommended) It starts Open. (The default itself is
  decided: off, [decided 10](decided.md).)
- **D7. Loopback in allowlist modes.** Built as recommended (A), the maintainer can change it. The maintainer's 2026-12-14 call to keep loopback open (local models, local HTTP MCP
  servers) was for plan threads with the network open; an allowlist is the user's own tightening. (A, recommended)
  In Allowlist and Model only, loopback only to listed ports (suggest 11434 for Ollama, 1234 for LM Studio); Open
  keeps all of loopback. (B) All of loopback in every mode: nothing local breaks, but any local proxy bypasses the
  list.
- **D10. An outside source that asks nothing needs a sandbox.** Proposed by the bot, awaiting the maintainer's OK: an
  outside source may be set to a level that asks nothing (Allow, [permissions](../../architecture/permissions.md#levels))
  on a bot only if that bot has some sandbox on, Codync's or the agent's own; otherwise its level is capped below
  Allow, at a level that asks.
- **D11. Plan threads and `/side` on an agent's own sandbox.** They stay on Codync's, the maintainer can change it. Proposed: the agent's own sandbox first where
  verified, else Codync's. An agent's native mode qualifies only after it passes the `tools/agent-upstream` `plan`
  scenario (which makes the agent write and checks the write is blocked) in that mode; the list of qualifying agents
  lives in `codync-agent`, and a failure after an agent update falls back to Codync's sandbox. Until verified, plan
  threads and `/side` stay on Codync's sandbox, whose read-only guarantee they depend on today
  ([spike](../codync-sandbox.md#agents-own-sandbox-for-plan-threads)).

## Outside sources

The design these refer to is [sandbox for outside sources](outside-sources.md). Recommendations in bold.

- **D12. The outside-sources choices** (Sandboxed / Not isolated / Off) and how they fit the one field (decided 9).
  Decided 10 turned the Codync sandbox off by default; that is not the outside page's **Off**, the gate that refuses
  outside sources, and which of the three choices the new default maps to is open. Also to settle with it,
  where the outside page and 3a disagree: the stored shape (`{outside, scope, writable}` there, the one field with
  `writable`, `network`, `domains`, `localPorts` in 3a) and the cap on writable folders (16 there, 32 in 3a). Earlier
  recommendation, made for a sandbox on by default: **all three**; Not isolated is the maintainer's "turn it off with the
  risk stated".
- **D13. Does Allow run sandboxed too**, where the sandbox is on? **Yes**: Allow on one bot isn't Allow on the whole
  computer. Today an app's thread at Allow runs as its bot does: held where Codync's sandbox holds the bot, else not.
- **D14. An unsupported computer**, where the user turned the sandbox on for outside sources: refuse, fall back to
  Ask, or let the user choose? **Refuse (the outside page's Off gate), with Not isolated offered**; Read still works. Cost: Windows service mode and agents like Hermes take no outside work.
- **D15. The user's own other computers** (network rule `allow`) too? **Yes, one rule.**
- **D16. An "also on this computer" choice?** **Yes, default outside only.**
- **D17. Can an outside turn write the bot's memory and instruction files?** **No, locked.**
- **D18. Can an app message a thread of this computer?** Settled: it was "no, until
  [trust domains](../../archive/trust-domains.md#the-one-rule) deliver it under the app's level" (decided there on 2026-12-17,
  without a card), and since #1116 they do ([MCP access](../../features/mcp-access.md)). The thread itself runs in no
  sandbox for it.
- **D19. User-added hidden paths** (`.env`) in v1? **Not yet; with the network allowlist.**
- **D20. Unverified agents** (Cursor, custom commands)? **Allowed, marked unverified.**
- **D21. Where Not isolated or Off is set**: per bot, per app, or per app × bot? **Per bot** (waits for the maintainer):
  one setting where the agent runs; per app × bot would be a column on today's app → bot access rows, if asked later.
- **D22. Not isolated's disclosure**: how concrete, a second confirmation, a lasting "Not isolated" mark, lowering
  outside levels while chosen? **Concrete examples, a second confirmation, the lasting mark; no automatic lowering**
  (waits for the maintainer).
- **D23. Which sources**: app threads only, or also `send_message` conversations, other computers and cloud
  assistants? **All outside sources; this computer stays out by default.**
- **D24. What the MCP API returns**: a boolean, or full / partial / off / unsupported with a reason? Paths? The tools
  it may use? Checkable before a call? In the tool descriptions? A warning when off? **The state with a reason, the
  level, no paths, no tool list (the level implies it), `bot_list` before a call, a line in the descriptions, a
  warning when Not isolated.**
- **D25. Where a no-bot thread's setting lives**: the computer (the no-bot box), a choice per thread, or the last
  thread's? **The computer**, the same field a bot has, shown in the computer's settings with a read-only line on
  the New thread page.
- **D26. An app's no-bot thread writes where?** **The folder the app gave (within its allowed folders), else its own
  folder.**
- **D27. Reading for outside threads**: the whole computer except hidden paths, or only the projects, the agent's
  files and system folders? **The whole computer in v1** (decided 3; toolchains read from many places), a stricter
  read choice later.
- **D28. Package caches**: private per sandbox, shared and writable, or shared and read only? **Private per
  sandbox**, the user's shared caches readable.
- **D29. The keychain and secret service**, reachable for the agent's own login? **Reachable, listed as a gap**:
  blocking it stops Claude Code from signing in on macOS.
- **D30. A blocked write**: a notice with a link to the settings, a card that adds the folder, or nothing? **A notice
  and a link** for outside text, never a card ([why](outside-rules.md#when-something-is-blocked)); see D4 for a
  bot's own work.
- **D31. A private `TMPDIR` per thread?** **Yes**, `/tmp` still writable.
- **D32. Windows no-bot own folders**: move them out of the data folder (on every OS), or make them `Partial` on
  Windows? **Move them, on every OS.**
- **D33. Who may change a bot's sandbox**: only the user's clients, or also the `manage` tools and MCP apps? **Only
  the user's clients** (decided for the switch of outside apps' threads; built so for the whole section, the
  maintainer can change the rest).
- **D34. The network allowlist's defaults**, when it comes: the agent's API, registries the user turns on,
  `github.com`? **Yes**, plus the domains the user adds. Not built so: the list starts empty beside the model's domains,
  since the card adds what a bot needs, and `github.com` is also a way to send data out. Still open.
