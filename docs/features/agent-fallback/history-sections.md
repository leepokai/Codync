---
description: Read when changing fallback bookmarks, history paging or who can read a handoff.
---

# Reading a handoff section

A recap or a catch-up can supply a `history/` bookmark to the existing `search_history` tool as
`from`. Use only an optional `limit` with it. Ordinary message IDs still page the
regular search independently. A nonblank query or place cannot accompany a bookmark. A reply sent during the current attempt stays inline. The bookmark stops before that attempt’s first live input.

- The host reads a bot's own visible messages or a thread's permitted home history.
  It checks the saved memory setting and excludes plain threads. A group side session
  gets no bookmark into a sibling thread or group transcript.
- The bookmark names a range within up to 120 messages. Its fingerprint covers the
  reader and folder, owner, source, reset markers, message IDs and revisions.
  It grants no access. The host rereads the visible range and checks the fingerprint
  on each call. Edits, withdrawals or a reset invalidate affected references.
  A stale section fails closed. Verify the current state before repeating any action.
- Results are newest first, ten by default and at most thirty. Each includes speaker,
  original ID, sequence, revision, creation time and up to 1,500 UTF-8 bytes plus an ellipsis.
  Text flagged by the memory credential check is withheld. Earlier pages use
  a new bookmark limited to the remaining rows. No copy of the chat is stored.
- PostHog counts `memory_tool` with `op=handoff`, outcome and refusal category
  (including `section_unavailable`). It receives no bookmark, content or path.

See `host/src/chat/memory/tools/section.rs` for the resolver.
