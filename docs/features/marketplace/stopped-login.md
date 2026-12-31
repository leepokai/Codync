---
description: Read when an agent's login stops working (a revoked token, a prompt refused for auth), or a sign-in done outside Codync should count again.
---

# A login that stops working

Part of [Marketplace and agent setup](../marketplace.md).

An agent's process keeps the credentials it started with, and its account check can still say signed in when they no longer work (`claude auth status` reports `loggedIn: true` with a revoked OAuth token). So a prompt the agent refuses for auth (`acp::needs_sign_in`, `agent/bot/sign_in.rs` `invite_sign_in`) always drops the bot's process. When that process was already running before the turn, the turn's messages go out again on a new one first (`agent_sign_in::send_again`), which picks up a sign-in done elsewhere.

Only a refusal on a process started for the turn posts the sign-in card and marks the login refused (`note_prompt_refused`; for a bot on a [login profile](../login-profiles.md) that login is the login profile, not the agent's own, which keeps its state). From then on its account check reads signed out, so the sheet offers to sign in instead of showing *Signed in*, until one of these:

- a prompt goes through;
- a sign-in finishes in Codync (a setup terminal that exits 0, `authenticate`, saved keys);
- its check says signed out once: a later "signed in" is then a new login;
- the saved login changed since, as a sign-in in a terminal outside Codync does ([#1635](https://github.com/leepokai/Codync/issues/1635)). `host/crates/agent/src/backends/login_stamp.rs` compares the time and size of the agent's sign-in files, where its environment puts them, and on a Mac the date of Claude Code's Keychain item, never the secret. The Keychain part is unit tested on sample output only, not checked against a real item.

The next check, such as **Check again**, then reads signed in, and the chat's sign-in card completes.

## Limits of noticing a sign-in done outside Codync

- Only the sign-in files `footprint.rs` lists (`CREDENTIALS`) and Claude Code's Keychain item are watched. An agent that keeps its login elsewhere (Kimi Code and Devin have no file listed) still reads signed out after such a sign-in, unless its check said signed out in between, until a prompt goes through or a sign-in finishes in Codync.
- A login profile's saved login isn't watched: its sign-in is done in Codync.
- The check of every agent (`refresh_sign_in`: at the host's start, and when Marketplace refreshes) uses the variables saved for each, but leaves a [closed vault](../connector-credentials.md#storage) shut. So after a host restart an agent whose login depends on them (a saved `CLAUDE_CONFIG_DIR`) isn't called signed out by a check that couldn't read them: it can't tell, until its sheet's own check, which opens the vault. Neither that check nor finding out the folder ends a refusal noted before the restart; a login saved in that folder after the refusal does (`Refusal::stands`, by the time kept with the waiting turn).

## A finished thread's card

A thread's sign-in card waits in its bot's chat for as long as its task does. A task that is over without the sign-in (a
routine's run that failed for it) leaves its card there: the user may still sign in to that agent. Once the bot runs
that login nowhere any more (its own agent, its threads' agent or a fallback of either: `fallback::runs_login`, as for a
[waiting routine](../routines.md)), no turn could complete the card, so it is cancelled (`stale_sign_in_card`): when the
bot's settings change, or at the next turn of its own agent for one left earlier (#1861).
