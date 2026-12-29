---
description: Read when you ask why the clients show a held turn, the default rules or this computer's own row as they do, or what this work was to count and test.
---
# Trust domains: clients, analytics and tests

The clients' side of [trust domains](../trust-domains.md), the default access rules, and what was to be counted and tested. Written on 2026-12-17, before it was built, and kept as it was: "today" is the day before. How it works now: [message levels](../../architecture/permissions.md#message-levels).

## UI

- **Who said it, a held turn, a thread's question in the chat**: **built** on every client:
  [whose words a thread got](../../features/work.md#whose-words-a-thread-got). The source line names the party, never its
  level; the level shows only when the turn was lowered (`held`). A held turn's cards offer no "Always allow".
- **App-to-app rows** in the access rules sheet: desktop `AccessRulesCard`, `AccessRuleSheet`; TUI MCP access sheet;
  iPhone and Android `NetworkSheet` (read-only).
- **Requests from threads**: the conversation's link row names the thread ("· ↪ thread "Fix login"").
- Website mockups that show a thread or the access rules (`web/app/components/`) change with the clients.

The fields a message carries for these screens: [message fields](../../architecture/permissions/message-fields.md).

## Default rules

**Built**, the host and every client ([access rules](../../features/codync-network.md#access-rules)). Decided on 2026-12-17: the built-in defaults show in the access
rules, can be changed and put back; an app without a level of its own follows the Any app default, one with its own
stays; the default for other computers can be changed; so can this computer's own row, Allow by default. All fields are
additive.

| Where | Shape | Means |
|---|---|---|
| `networkView` `accessRules`: a default row (`cloud:* → *`, `session:* → *`, `app:* → app:*`, `app:* → *`) | `defaultLevel` beside `access` | always listed, last in its group; putting it back is `setAccessRules` with the row at `defaultLevel`. `default: true`: it is at it now |
| the same, `app:* → *` | `defaultLevel: "auto"`, `label: "Any app"` | what an app without a row gets; the English label is for clients that don't know `app:*` |
| the same, `app:* → app:*` | `defaultLevel: "allow"`, `label` and `toLabel` `"Any app"`, `toKind: "app"` | what a pair of apps without a row gets; `allow` is "as the sending app", holding nothing more |
| the same, `app:X → *` | `inherited: true` | the table has no such row: the host filled in what X inherits. New clients don't list it; older ones do |
| a group of `kind: "computer"` | `defaultAccess` (there today), `defaultLevel: "auto"`, `levels` | what a computer no row matches gets in that network; no `read` |
| a new group `{kind: "local"}` | `access`, `defaultLevel: "allow"`, `levels` (all five), `detail`, `rows: []` | this computer's own row. `detail`: English, what it covers and what it doesn't. No rows, since older clients send back every row they get |
| `setAccessRules {rows?, local?}` | `local`: a level | sets this computer's own row; either may be left out and stays as it was |
| `setNetworkRules {network, rules?, defaultAccess?}` | `defaultAccess`: `deny`, `ask`, `auto`, `allow` | sets the network's default; either may be left out and stays as it was. `networkView`'s `networks[].defaultAccess` follows |
| a message in a thread (`data`) | `rowLevel`: `ask`, `auto` | this computer's own row holds the turn that handles it; not for show by itself (`held` is) |

- **Deleting** an app's own row (`app:X → *`) makes it follow the default again.
- **A filled-in row is never saved.** A client sends the whole table back, so the host skips an `app:X → *` the table
  doesn't have whose level is what X inherited before the save; at any other level it is the user's. It goes by its own
  table, never by an `inherited` a client sends. Rows an older client wrote out already stay as they are: they can't be
  told from the user's own, and dropping one would widen that app once the default is raised. They show as rules, and
  deleting one makes the app follow the default.
- **This computer's own row** holds messages between its threads (`tell_thread`), from a thread to its bot's chat
  (`ask_chat`) and between its bots (`message_bot`), answers included, at `min(row, the recipient's own mode)`. Read and
  Deny refuse when sent. It holds only the turn that handles the message: that turn's reports and answers to its own
  chat don't carry it. Not covered: what the user writes, work a chat hands to its threads and tells them, a thread's
  report, `answer_thread`, group chats, and the host's own notices.
- **What can't be read is never wider**: a table, a network default or a local row the host can't read counts as Deny.
- `setAccessRules`, `setNetworkRules` and `mcpClientUpdate` are for this computer only (`devices::LOCAL_ONLY`): no
  phone, outside app or bot changes a level.

## Analytics

Feature use only, never content:

- `cross_domain_message`: `from`, `to` (`local`, `app`, `session`, `cloud`), `via` (`tell`, `ask_chat`, `message_bot`,
  `answer`, `thread_send`), `level`, `outcome` (`sent`, `refused`, `cant_hold`).
- `turn_finished` gains `ceilingFrom: message` beside its `ceiling`; `message_steered` gains `held` for a message that
  waited rather than join a freer turn.
- `thread_messaged` loses `above` and `one_way`, gains `app_rule` and `cant_hold`; `chat_asked` gains `from` (`bot`,
  `user`, `app`); `run_replied` gains the thread's `source` (`thread_replied` is already the event of `tell_thread`'s
  answers).
- `access_rules_changed` counts app → app rows.
- Failure events for the Bug fixes dashboard where a stage replaces a check (`above`, `one_way`, `not_handed_out`).

## Tests

- Unit: a message carries the lower of its domain level and its turn's carried level; `hold_turn` with stamped
  levels, a fallback step after it; the queue batches only equal levels; a lower message neither joins nor stops a
  freer turn, an equal or higher one joins; `UNDER_CEILING` lets the three messaging tools through for a message's
  ceiling, not a network rule's; `answer_thread` only to an open question; `Inflight` resumes a held turn held.
- Host e2e (`host/tests/work_e2e.rs`, `team_e2e.rs`, `mcp_access_e2e.rs`, scripted agents): your thread's `ask_chat`
  and `message_bot` answers return to it; two threads' requests in one conversation, answered in turn; app X at Ask
  messages a Bypass thread, whose turn asks a card and whose next turn doesn't; X's thread's `ask_chat` holds the
  chat's turn and the chat is free after it; X's thread messages bot B under its row for B; an agent without a careful
  mode refuses the message and the thread goes on; a restart mid-held-turn resumes it held.
- App-to-app, two clients on a real host: through without a row at `min`; a row at Ask holds the turn; Deny closes one
  direction and its answers; `reply` refused while the way back is closed.
- Clients: Playwright (desktop) and Maestro (phones) for the source chip, the held turn and the rows; TUI snapshot.
