---
description: Read before you change what a turn does while the computer is offline, or when a bot moves down its chain, or doesn't, with the network down.
---
# Offline

Part of [agent fallbacks](../agent-fallback.md#the-network): a failure while the computer is offline moves nothing, and
the turn waits for the network.

No agent says "offline": Claude's adapter answers a refused or unreachable API as `-32603` "API Error: Connection
refused … (ECONNREFUSED)" with `errorKind: server_error` (an overload), one that names no category passes on
[words that read as an overload](error-words.md) too, and an agent that can't reach its sign-in server may say it's
signed out. So before a failure moves on, the actor checks the network (`fallback::network`,
`went_offline`): a TCP connection to `api.anthropic.com`, `chatgpt.com` or `1.1.1.1` on 443 (or to the proxy the agents go through, as `codync_agent::proxy::addresses` reads it:
`HTTPS_PROXY`/`ALL_PROXY`, else the system proxy of macOS or Windows; a proxy set only in a bot's command or login profile isn't seen), 3 s each, any one answering being online; `CODYNC_NET_PROBE` (`host:port,…`) replaces them
(the test hosts point it at their own port, `fallback_network_e2e` at a closed one). It's skipped for what only the
agent's account explains (a usage limit, credits, a rate limit, a missing model or mode) and for a failure that doesn't
move on (no `Reason`): only an overload, a sign-in, a start failure or [an agent that said nothing](../chat-messages/silent-turns.md) may be the network's (`Reason::may_be_network`). Offline:

- The chain stays where it is, nothing rests and no agent is marked tried, and no sign-in card is posted.
- The failure notice says "This computer is offline, so no other agent was tried. Your messages go out again once it's
  back online." with no `resend` (there is no time to show), and the turn waits (`fallback::resend::for_network`, `kv`
  `fallback.resend.<bot>` with `since`, when the outage was found; armed again after a host restart).
  A thread's task waits with it, reading working, not needs you (`Held::Network`, activity "Waiting for the network to come back", no push); stopping the task
  lets the wait go. *Resend when the limit resets* doesn't govern it: a turn that failed offline waits if
  it has something to send again.
- Every 5 s it looks again; once online, the rests the outage caused end, a login's or one of its models'
  (`rest::end_outage`: an overload, a start failure or a silence from 30 min before it was found on), and the messages go out again from the first
  agent in the chain that isn't resting. `network_wait {outcome: waiting | resent | cancelled}`.

A fallback that fails to start during a handoff gets the same network check. For example, if the
first agent reaches its usage limit and the next cannot sign in while offline, the first keeps its
quota rest. The second waits for the network without requesting sign-in. A failure to save the
retry reports `network_wait` with outcome `save_failed`.
