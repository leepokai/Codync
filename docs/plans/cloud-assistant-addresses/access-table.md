---
description: Read when you ask why one table says who may do what on a computer, why its defaults are auto, or what the older switches became.
---
# Cloud assistants: one access table

Part of [cloud assistant addresses](../cloud-assistant-addresses.md). Designed on 2026-11-29 and kept as written: "today" is before it was built. How it works now: [access rules](../../features/codync-network.md#access-rules); where it was built differently: [rollout](../cloud-assistant-addresses.md#rollout).

## Contents

- [3. Permissions: one table](#3-permissions-one-table)
- [4. One principal model](#4-one-principal-model)
- [5. Wire, protocol and compatibility](#5-wire-protocol-and-compatibility)
- [6. Privacy](#6-privacy)

## 3. Permissions: one table

**Decision**: one rules table per computer, keyed by sender, replacing the Cloud assistants switch, the per-bot
cloud flag and #649's three levels. The network rules are its rows for other computers.

- **Rows**: `{from, to, access}` in kv `access_rules` (`network/saved.rs` moves each network's rules in, tagged
  with its network; `Node::set_rules` still gets that network's rows, so the crate doesn't change). `from` is one of:
  `cloud:*`, `cloud:<clientId>` (shown as its address); `session:*`, `session:<address>`; `app:<id>` (#649's
  token apps); `<agent>@<computer>` with its network, as today. `to` is a bot or session address, or `*`. First
  match wins, as today; within a kind, specific rows sort before `*`.
- **One scale**: `deny < read < ask < auto < allow`. `read` is new: list and read (`list_bots`, `thread_list`,
  `thread_read`, `thread_wait`, `worker_capabilities`), send nothing. #649's `readOnly` is `read` and `full` is
  `allow`. A level means the same on every path: `message_bot` runs the bot's turn under it as a ceiling (the
  [ceilings](../../features/codync-network.md#ceilings-auto-and-ask) already built; `allow` = as the bot is set),
  `thread_launch` and the other worker tools act at it. Routines, workflows and picking modes stay behind `allow`
  plus #649's per-app scopes. Each row kind offers only the levels it can take, sent with the rows (as `sessions::LEVELS`
  does): computers `deny`/`ask`/`auto`/`allow`, session mailboxes `deny`/delivered (a session can't be held to a
  ceiling), cloud and apps all five.
- **A cloud letter through another computer** keeps `cloud-assistant` as its sender on the wire, so older computers
  still apply their switch, and adds `meta.cloud: {client, address}`. A newer receiving computer applies its
  `cloud:` rows for that client **and** its row for the sending computer; the stricter wins (what package 4
  planned). The sending computer is a member, so its word for the client is as good as its word for any of its
  agents.
- **Defaults** (no row), chosen so a new user's inbound rules just work (2026-11-29): `auto` wherever a
  sender can be held to it. `session:*` `auto`; a new token app `auto`; computers the network's default (`auto`);
  `cloud:*` `deny` while cloud assistants are off or the computer isn't in the account, and turning them on sets
  `cloud:* → * auto`. No default is ever `allow` for anything that can be held to a ceiling: `allow` exists only on a
  row the user set to it.
- **Where `auto` can't hold**:
  - **Letters into a session's mailbox** are delivered by default: a session can't be held to a ceiling, so its own
    agent settings govern what it does with a letter. The one exception where a level means "delivered" (session
    mailbox rows offer `deny` and delivered).
  - **A bot whose agent can't be held to `auto`** (no mode careful enough) runs a request from a sender at `auto`
    as `ask` instead: every request is an approval card on the user's devices, never a refused turn. Turning cloud assistants on in the desktop app or the terminal sets `cloud:* → * ask`. The account
  invariants stay on the cloud rows: above `deny` only while the computer is in the Codync account
  (`assistantsAvailable`), and a state pull with no owner resets them to `deny`, so the next account is asked again.
- **No separate cap** (decision 3): `mcpMaxAccess` goes; the table is the one place to look.
- **Who edits**: the table is loopback only (`setAccessRules`, desktop app and terminal), like the network rules.
  Phones show it read-only on the Network page, grouped Cloud assistants / Sessions on this computer / Apps / each
  network's computers. The bot editor's **Reachable by cloud assistants** switch stays on every client as a view of
  one row (`cloud:* → <bot> deny`): any paired device may add or remove that row only, as it may flip the switch now.
- **Migration**, once at the first start of the new host (kv `access_migrated`), never widening what a sender could
  already do on some path, and never producing `allow` (decision 1). Every row is a cap on what the user's settings
  allowed: migration never raises a level.

  | Today | Becomes |
  |---|---|
  | Cloud assistants off | nothing (`cloud:*` defaults to `deny`) |
  | Cloud assistants on | `cloud:* → * auto` (decision 1; #649's levels never reached `main` and default to Auto there, so they don't lower it) |
  | A bot with Reachable by cloud assistants off | `cloud:* → <bot> deny`, before the `*` row |
  | Sessions here | `session:* → * auto`, the default (a lower `mcpLocalAccess` the user set on `dev` carries over) |
  | #649 apps | `app:<id> → * min(level, auto)`, and `allow` only for an app the user explicitly set to Full |
  | Each network's rules | moved as they are, tagged with the network |

  The old kv keys stay until the cleanup phase. `access_migrated` reports the counts.
- **Older apps**: the host keeps sending `assistants` (any `cloud:` row above `deny`), `reachableByAssistants` per
  bot and each network's `rules`; an older desktop's `setAssistants off` puts the `cloud:` rows aside (kv, a client's own
  included) and leaves `cloud:* → * deny`, and `on` brings back the rows put aside, or `cloud:* → * ask` when there
  are none, so off and on again restores what was there (tested with an older desktop); an older phone's bot switch writes the bot's row. An older app shows `read` as Deny, never
  wider (the rule that already holds for new levels). No `minApp` raise until the cleanup phase.

## 4. One principal model

Every sender is an **agent with an address, a mailbox and a level** on each computer:

| | Address | Mailbox | Level from | Hears of mail |
|---|---|---|---|---|
| Codync bot | `reviewer@desk` (`network_handles`) | its chat (letters start turns) | rows for its computer (from elsewhere) | starts a turn |
| Session here | `api-claude@desk` (`session:<key>`) | `network_mail` | `session:` rows | pull, turn or push tier |
| Token app (#649) | its app name (`app:<id>`), not on the Network | none (it polls `thread_wait`) | `app:<id>` row | — |
| Cloud assistant | `chatgpt@cloud` (account) | `network_mail` on each computer | `cloud:` rows | pull only |

What stays different for cloud assistants:

- **Never woken**: tier `pull` for good; MCP can't call a hosted assistant. Senders are told it reads its mail when
  the user next talks to it.
- **Not end-to-end encrypted**: what it reads and writes passes through Codync's cloud and its provider; the only
  sender kind the cloud can read. That's why its rows default to `deny` and need the account.
- **Several mailboxes**: one per computer, merged by the Cloudflare Worker, where every other agent has one.
- **Not offered to other computers**: nothing elsewhere can write to it; a computer's own agents can.

## 5. Wire, protocol and compatibility

- **Cloudflare Worker** (`cloud/src/routes/assistant.ts`, `auth.ts`): `verifyAssistant` returns the client; the D1 tables
  and migration above; `client` added to `POST /internal/assistant` and `assistant.call` (§7.9, both languages of
  the relay reference); new tools `whoami`, `check_inbox` (fan-out, `waitSecs` ≤ 8, `cursor`), `set_name`;
  `read_replies` marked deprecated; `GET`/`PATCH`/`DELETE /v1/assistants` for the apps; `assistants` in
  `/v1/host/state`. Deployed by hand (`deploy:dev` after the merge into `dev`, `deploy:main` from the release PR's gated head right before the merge into `main`, which `release-pr` does: [releasing cloud changes](../../guides/environments-and-deployment.md#releasing-cloud-changes)).
- **Host API**: `networkView` gains `assistants` (address, label, domain, last call, unread) and the grouped
  `accessRules` with their `levels`; `setAccessRules` (loopback). `setNetworkRules` stays, replacing one
  network's rows (the network rule editors use it); `setAssistants` stays as an alias until cleanup.
- **Crate**: `AgentKind::Cloud` (one minor `codync-network` bump); `cloud` stays a name a computer may take. Letters:
  `meta.cloud` only (host level; under `MAX_META`).
- **Mixed versions**: the Cloudflare Worker ships first. An older host ignores `client` and keeps answering for the shared
  `assistant`; one that answers `unknown tool` to `check_inbox` or `whoami` shows as "update Codync on <computer>"
  in that computer's slot while the others answer (#649's mapping). An older computer in the network sees
  `cloud-assistant@desk` and its switch, as now. No `minApp` change in phases A–C.

## 6. Privacy

- D1 gains, per account, each assistant's client id, address, label, domain and last call: no content. The privacy
  page and the manual's Cloud assistants page say so.
- Letters to an assistant are read by Codync's cloud and the assistant's provider when it reads them; the sending
  agent's result says so.
- Labels are the client's own claim; the apps always show the domain next to them, and names come from the domain.
- Analytics never carry letter text, addresses or labels; only the client's family (`chatgpt`, `claude`, `grok`,
  `other`).
