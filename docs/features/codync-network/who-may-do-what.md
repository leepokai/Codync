---
description: Read when changing who may invite, promote or remove computers in a Codync network, or how the signed roster counts and drops entries (`host/crates/network/src/roster.rs`).
---

# Who may do what in a network

The roles are in the [overview](../codync-network.md#who-may-do-what). Each is worked out from the roster, a log of
signed changes that every computer keeps a copy of.

A removed computer stays removed; it rejoins only with a new key. `--cascade` also voids every computer it
admitted (a stolen one). Every computer compares rosters with the others when it starts and every 6 hours, so one
that was off learns of a removal.

- **Recovery wins.** Only the root removes the current owner, and an owner that a later owner (or the root)
  removed with `--cascade` removes and promotes no one, whatever time it signs with: a stolen owner can't undo its
  replacement with backdated entries.
- **A removed admin decides nothing more.** When the owner removes one (or a former owner), it signs again what counts
  of that computer's decisions and voids the rest with the removal, so everyone it admitted stays, with the same name
  and role (`Roster::settle_removed`). An owner that removed one before does so at its next start. A computer that admin
  let in without the owner having heard of it yet has to join again.
- **The log stays small.** Every copy keeps only entries that can count: none by a computer the log never let in,
  no admissions, promotions or removals by plain members, each computer's newest location only (none for a removed
  one), and at most 256 entries per computer, each within bounds (a name a computer could have, at most 64
  addresses, 8 KiB in all). So the whole roster always fits in the one frame (1 MiB) a hello carries it in.
