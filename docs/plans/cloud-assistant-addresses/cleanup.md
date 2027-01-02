---
description: Read before you remove read_replies, setAssistants, reachableByAssistants or the other names kept for apps and hosts from before the access table.
---
# Cloud assistants: cleanup

Part of [cloud assistant addresses](../cloud-assistant-addresses.md). Phase D. Of the code it names, the places were true on 2026-11-30: look them up again.

A–C kept the old names working so that apps and hosts from before them go on working. D removes them in two parts,
each its own PR into `dev` through `after-code-change`, each started only once its gate holds. Until then nothing here is
done, and nothing else depends on it.

## Contents

- [D1: remove `read_replies`](#d1-remove-read_replies)
- [D2: the `minApp` raise](#d2-the-minapp-raise)

## D1: remove `read_replies`

**Gate**: in a release that has B, `read_replies` is under 5% of `check_inbox` calls for four weeks in a row. The
host counts every call in `assistant_tool` (`tool`, `caller`, `outcome`; [analytics
events](../../reference/analytics-events.md)). In PostHog (SQL):

```sql
SELECT toStartOfWeek(timestamp) AS week,
       countIf(properties.tool = 'read_replies') AS read_replies,
       countIf(properties.tool = 'check_inbox') AS check_inbox,
       round(100 * read_replies / greatest(check_inbox, 1), 1) AS pct
FROM events
WHERE event = 'assistant_tool' AND timestamp > now() - INTERVAL 6 WEEK
GROUP BY week ORDER BY week
```

Too few calls to judge (a handful a week) counts as not yet: wait, don't remove on noise.

**Remove** (tools aren't app-facing: no `minApp` change, no version gate):

- Cloudflare Worker: the `read_replies` entry in `cloud/src/routes/assistant-tools.ts` and its name in `FAN_OUT`; its tests in
  `cloud/test/`. Deploy `dev` after the merge (`cloud/` changed).
- Host: `host/src/chat/team/assistant/replies.rs` (`read_replies`), its arm in `assistant.rs` (`"read_replies" =>`)
  and its entry in the tool list there; the name in `chat/team/control/access.rs` (the Messages class) and in
  `host/src/mcp.rs` (`reads`, the acknowledging tools); the `read_replies` mentions in `network/sessions.rs` and
  `sessions/inbox.rs` (the reply letters stay: `check_inbox` returns them with `replyTo` and `status`).
- An old caller then gets `unknown tool`, which the Cloudflare Worker already turns into a message; nothing else to handle.
- Docs: this plan (D1 Built), `docs/features/cloud-assistants.md`, relay §7.9 (both languages),
  `docs/reference/analytics-events.md` (`assistant_tool` no longer "tracks `read_replies`"), the manual's Cloud
  assistants page if it names the tool.

## D2: the `minApp` raise

**Gate, met**: `MIN_APP` is 2.66.0 since `2e8c3decf6` (2026-12-26), and the first app with C is 2.55.0. What it asked: an app release with C is live on **both** the App Store and Google Play, and the raise is held by the
[release gate](../../reference/compatibility.md) like every `minApp` raise. Raise `MIN_APP` in `host/src/compat.rs` to
the first app version that has C, and write its line in compatibility.md (what an older app would get wrong).

**Order**: today's clients still use some of these, so the change moves them first, in the same PR:

| Old name | Who still uses it (2026-11-30) | Move it to |
|---|---|---|
| `setAssistants` | desktop Computers page switch (`store/cloud.ts`, `ComputersView.tsx`), terminal UI network sheet (`tui/manage/network.rs`), `codync-host cloud --assistants` (`cloud_cli.rs`) | a `cloud:* → *` row through `setAccessRules`; keep the *set aside / bring back* behavior (`access/switches.rs`) if the switch stays, else drop it with the switch |
| `setNetworkRules` | desktop network rule editor (`store/network.ts`), terminal UI (`tui/manage/network_rules.rs`); the host builds that network's rows (`access::set_network`) | either keep it as the one way to edit one network's rows (it is not only an alias since C's review) and just drop "alias" from the docs, or move both editors to `setAccessRules`: decide in D2 |
| `networkView.assistants` | desktop bot editor (`BotEditorView.tsx` shows the switch only when it's true) | the access view (any `cloud:` row above Deny) |
| bot `reachableByAssistants` | every client's bot editor (desktop, iOS `Bot.swift`/`Models.swift`, Android `BotDraft.kt`/`HostClient.kt`, terminal UI `tui/app/bot.rs`); host `hub/sync.rs` derives it from the table, `hub/bots.rs` writes the row | the bot's `cloud:* → <bot> deny` row. If the per-bot switch stays (likely: phones may flip it, §3), keep the field as the table's view and drop only `BotConfig.reachable_by_assistants` (`store/model.rs`), which nothing reads after migration |
| each network's `rules` in `networkView` | every client's list of a network's rules (looked up 2027-01-02): desktop `NetworkCard.tsx`, iPhone `NetworkPage.swift`, Android `NetworkPage.kt`, terminal UI `tui/manage/network.rs`. Each rule also says [which part of it names nobody](../../features/codync-network/rules-that-name-nobody.md) (`missing`) | the network's rows in `accessRules`, which have no `missing` yet; then drop |

**Then remove**:

- Host: the `setAssistants` and (if decided) `setNetworkRules` arms in `api/remote.rs` / `api/network.rs`, their
  entries in `api/devices.rs` and `analytics/observe.rs`; the alias wording in `chat/team/assistant.rs`
  (`setAssistants`) and `analytics/event.rs`.
- Old kv keys: `cloud_assistants`, `mcp.maxAccess`, `mcp.localAccess`, each app's `access` in `mcp.clients`, each
  saved network's `rules`. **Keep `access/migrate.rs`**: a host can still update straight from a version before C,
  and it reads these keys once. So D2 doesn't delete the reader; it makes the migration delete each old key right
  after it has written the table (and a one-time pass deletes them on hosts that migrated already, when
  `access_migrated` is set). Dropping `migrate.rs` itself waits until no supported host predates C.
- The `readOnly`/`full` serde aliases on `Level` (`host/src/access.rs`) stay while stored threads may say them;
  remove them only with a one-time rewrite of stored threads, or leave them.
- Cloudflare Worker: the connector schema still says `readOnly`/`ask`/`auto`/`full` (`LIMIT` and `approval` in
  `cloud/src/routes/assistant-tools.ts`). Switch to `read`/`allow` (with `ask`, `auto`) only once hosts before C
  are gone, since they know only the old words and the Cloudflare Worker ships first; hosts from C on accept both. Check the
  host versions still calling the Cloudflare Worker before switching.
- Tests: the older-app cases (`a_table_saved_as_shown_keeps_the_older_switch_working`,
  `the_older_switch_puts_the_cloud_rows_aside_and_brings_them_back` in `access/tests.rs`, the `set_assistants` cases in
  `remote/owner.rs`) go with what they test.
- Docs: this plan (D2 Built), `docs/features/codync-network.md` (Access rules: no aliases),
  `docs/features/cloud-assistants.md`, `docs/features/mcp-access.md`, relay §7.9, compatibility.md, and the manual
  pages that mention the Cloud assistants switch.
