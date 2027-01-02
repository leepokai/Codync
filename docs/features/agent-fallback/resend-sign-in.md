---
description: Read before you change what a sign-in, a re-check of one or a host start does to a turn waiting for a limit to reset.
---
# A sign-in while a turn waits for a limit

A turn every agent of its [chain](../agent-fallback.md) rests for waits until the first limit resets
(`fallback::resend`). A sign-in sends it before that only when the turn needed one. The logins that count are kept with
it (`Pending::sign_ins`), so a host restart keeps them:

- **Refused**: an agent of the chain refused the turn as signed out, or rested as signed out when the turn began to
  wait (`refused_as_signed_out`). It goes out once that login is found signed in.
- **Given**: the user signed in to an agent of the chain again in Codync, or gave it a key, while the turn waited
  (`fallback::given_keys`), maybe on another account. It goes out once that login is found signed in.

Finding an agent signed in that was only out of usage says nothing new, so its turn keeps waiting for the reset. Every
host start, re-check of the agents (`agent_sign_in::refresh`) and first answer of an agent finds that.

- **After a restart** a login that refused a waiting turn still counts as refused (`backends::note_prompt_refused`):
  the agent's own check can say signed in with a revoked token. As before the restart, a sign-in, in Codync or
  [outside it](../marketplace/stopped-login.md), or a prompt that gets through ends that. A login the bot's chain has left since doesn't: it can't send the turn. Once it's
  found signed in, it no longer counts as having refused it.
- **Never twice**: whoever sends a waiting turn takes its row first (`Store::kv_take`), so its time, a sign-in and a
  [limit reset early](early-reset.md) at once send it once.
- **Analytics**: `resend` `sent` carries `signIn: true` when a sign-in sent it, with `stillResting: true`, a failure,
  when no agent of its chain was free all the same. A **Given** login never counts as that failure: its rest may be the
  last account's.
- **Limit**: the notice of a turn a sign-in sent early keeps the time it was due (`resend::mark`), so the apps read
  "Resent at 7:42 AM" though it went out before that.
- **Switch back sends nothing early** (`Actor::switch_back`): it ends the rest of the agent heading the chain, and a
  turn already waiting keeps its time and its "Will resend at …" notice. A new message starts on that
  agent at once.
