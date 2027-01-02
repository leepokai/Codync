---
description: Read before changing how the desktop app caches bot history in localStorage, or when localStorage quota failures return.
---
# Desktop mirror cache

Part of the [desktop app](../desktop-app.md). `apps/desktop/src/renderer/store/mirror-cache.ts` bounds what
`bot-mirror.ts` writes to the renderer's `localStorage`.

The cache gives the app instant launch and offline reading. It is not the source of truth: the computer's host owns
the history and answers older pages. Chromium gives one origin about five million UTF-16 code units of `localStorage`,
and the mirror keys share that quota with drafts and small preferences. Mirrors keep at most three million code units
in total, divided by the number of `codync-mirror-*` keys, so the small records keep room.

Each computer writes one key. Inside it, every bot keeps a contiguous newest tail, never a hole in the middle. Bots
take entries round-robin from newest to older, with recently active bots first when the whole budget cannot hold one
entry for each bot. Entries of a group another computer owns stay out of this computer's mirror, as before. Failed
messages whose ids still start with `local-` are kept even over budget because they may exist nowhere else.

A write refused by the quota retries with a halved budget, up to eight writes. When shrinking cannot make the write
succeed, the app reports `mirror_cache_save_failed` once for that computer mirror. The event carries only `quota` or
`other`, never message content.

When the set of mirror keys changes, a write also bounds oversized mirror copies already on the device, including one
whose computer no longer attaches here. This shrinks a mirror written while it was alone after another computer attaches.
An oversized copy that no longer parses as JSON, or no longer has the cache's bot and entry arrays, is removed: the app
could not read it even before bounding. Readable copies keep their metadata, bots and unsent local messages, and their
hosted entries are capped by the same rule.

`historyBots` records bots that still have host history although no pageable host entry fit in the cache. It lets
relaunched sessions keep paging older history for them. Taking over or resetting a host, and refetching history,
clears stale marks so a bot whose history is known complete is not offered older pages forever.
