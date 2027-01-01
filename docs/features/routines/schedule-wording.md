---
description: Read before you change how a routine's schedule reads (`Trigger::description`), or when one shows in English in another language.
---
# How a schedule reads

The host writes one English sentence per trigger (`Trigger::description` in `host/crates/schedule/src/lib.rs`), sent as
`triggerDescriptions` and as the editor preview's `summary`. Each client translates the whole sentence through its
[catalog](../../guides/localization.md), so a sentence reads translated only when the catalogs have its pattern.

| Trigger | Sentence |
| --- | --- |
| `interval` | `Every 2 hours`, in the largest unit that divides it (days, hours, minutes, seconds) |
| `once` | `Once at 2026-11-23 17:30 (CST)`: the clock and zone of the computer the host runs on (`local_time`), not the device's |
| `cron`, `*/N * * * *` with N from 2 to 30 that divides 60 | `Every 15 minutes`, with no zone: the gap between runs is the same in every one |
| `cron` in a calendar style (`calendar_phrase`: hourly, daily, weekdays, one weekday, one day of the month) | `Every day at 09:00, 18:00 · Asia/Taipei` |
| Any other `cron` | croner's own sentence, then the zone |
| `webhook`, `event` | `When a webhook fires`; `github · pull_request` |

**Limit:** any other cron (`*/25 * * * *`, `*/15 9 * * *`, `0 9 * * 1,3`) reads in English in every language, since
croner writes its sentence and the catalogs have no pattern for it.
