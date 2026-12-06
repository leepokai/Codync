# Bot Manager

One agent, one model and that model's settings applied to many bots at once, on every computer the
account reaches. Desktop app only for now: batch swapping is a desktop-shaped workflow, and each
phone's bot editor already picks a model per bot (see *Notes*). User manual:
[Bot Manager](../../web/content/docs/bot-manager.mdx).

## Opening it

The sliders button at the top of the bot list, left of the computer filter (`ChatWindow`'s sidebar
header); in a narrow sidebar, the same sliders button sits in the rail actions under the roster. It
opens a sheet, top to bottom: the agent and model picker, a search field over the bots, `Select all`
/ `Unselect all`, `Pause checked` / `Resume checked`, the bot list with a checkbox on each row, and
`Apply`.

## Choosing what to apply

The top section is the same picker the bot editor uses (`ModelPicker`, not a copy): pick the
agent first (`Search agents`), then the model (`Search models` — typing `free` lists the free
models), and the model's own settings under it, such as the reasoning slider. Leaving the model at
`Default` applies the agent's default to every checked bot, which every computer allows.

## Choosing the bots

The list is every bot on every computer the account reaches — the sidebar's computer filter, hidden
computers and bots hidden from the roster don't limit it; a bot's computer is named under it when
the account has more than one. Groups are not listed: they carry members, not a model of their own.
The search field filters by name, description and last message, reusing the sidebar search's matcher
(`botItems`, matched with `matchItems`). `Search models too` is on, so the same field also matches the row's model path: the
agent, a named login profile, and the model id, joined with `->`. `Select all` / `Unselect all` act
on what the filter is showing. When the bots run on
more than one agent, a provider menu beside the model-search switch narrows the list to one of them; it lists only
agents the roster actually runs, and a choice whose bots have all left is forgotten. A bot whose
record carries `paused` says `Paused` under its name.

## Apply

Each checked bot is saved one at a time, in roster order, as a **minimal patch**: only the bot's id,
backend, login profile, model and model options (plus `command: null` when the target is a listed
agent, as the bot editor's agent change does — a stale custom command would otherwise keep
launching), plus the snapshot's agent and login as `expectedBackend` and `expectedLoginProfile`. The login profile is
the bot's own
when its agent stays the same (or the default login when it moves to another agent, because a
profile belongs to one agent). The host compares both expectations with the bot's current agent and login
under the same lock as the save: if another window or device changed either while catalogs loaded or
earlier rows saved, the row fails instead of restoring the old agent or login. Retry uses the fresh roster
row. A host without `hello.modelManagerApplyGuard` is asked to update rather than applying without
that check. The picker's rail still shows one seat per agent (its default login), because that seat
chooses the model; each row is then checked and saved on the login it keeps.
The host merges
the patch over the bot's state as it is at that moment under one lock (`updateBot`'s patched merge),
so an unrelated change that landed while the batch ran is never written back, and on another agent
the bot moves to that agent's Auto mode on the host's own rule while a login profile that doesn't
fit the new agent is dropped by the host's profile settle. The patch itself doesn't send the
fallback list, but the host's fallback tidy runs on every bot update: a fallback step that would
duplicate the new primary agent (same backend and login) is dropped then, exactly as the bot
editor's agent change does. As with any model change in the bot editor, applying restarts the bot's
agent session — the chat history stays and the agent starts fresh with the new model. Fast mode is
not touched.

Before anything is saved, each bot's own login is asked the host's own question: `checkModelOptions`
with the model and settings the plan applies. The host reads a fresh model list for that login and
judges the pick itself (`check_options`), so the desktop keeps no copy of the rule. A bot whose
agent-on-that-login doesn't offer the model is skipped and marked *Not available on {computer}*. A
bot whose model is offered, but does not list the chosen setting values, is skipped and marked
*Those settings aren't available on {computer}* — the same settings are not written onto a computer
that lists different values. A bot whose answer couldn't be read or hasn't come is not written
either — its row is marked *Couldn't check {computer}'s models*, because saving an unverified model
id or unverified settings would be worse than doing nothing. The agent's default asks nothing when
Apply sends no settings with it. Settings sent with that default are judged against each computer's
current model. A custom command, which the manager doesn't offer, has no catalog: the host answers
it without a list. A closed sheet or a changed pick stops the run: bots already saved keep their new
model, the rest are left alone. Row results (✓ *Applied*, a skip reason, or the save's error) stay on
the rows until the sheet closes.

One check is made per computer and login profile per apply, so swapping a model onto twenty bots
costs one host check per distinct login plus the saves. Choosing the agent's default model with no
settings asks nothing and is allowed on every computer. Settings chosen for that default are checked
on each computer, the same way a named model's settings are. The check is made after the computer
has answered its `hello` (`store.ready()`), never before: after a restart the cached bots of a
computer that has not connected yet are shown, and asking then would tell the user to update a host
that a current host is. For the same reason the older-host guard (`hello.modelManagerApplyGuard`) is
read after that wait: a host that cannot make its login check atomic with the save is refused, and
one that is merely still connecting is not.

## Pause and resume in bulk

`Pause checked` and `Resume checked` act on the same checked bots Apply does — only the checked
bots the filter still shows, one at a time, each as `{ id, paused }` and nothing else. This sheet
does not add the host's pause field; that stays with the pause change. A host that does not echo
`paused` still returns success, and the row does not say paused: it says *Not applied on this
computer* and the call is counted as `unconfirmed`, apart from a call that failed (`error`). A host
that echoes `paused` equal to what was asked shows *Paused* or *Resumed*.

## Analytics

One `model_manager_applied` per Apply — including a run that ended early (sheet closed, pick
changed): `requested`, `applied` and `failed` counts, plus one count per failure kind —
`model_missing` (the computer's agent doesn't offer the model), `catalog_unreadable` (its model list
couldn't be read), `settings_rejected` (it lists other values for the chosen settings), `host_guard`
(its host is too old to apply safely) and `save_error` (the save failed). The five sum to `failed`;
rows the run never reached are the remainder (`requested - applied - failed`). One
`bot_manager_paused` per bulk pause or resume, with the same requested/applied/failed counts,
`unconfirmed` (the host answered without confirming the flag) and `error` (the call failed), which
sum to `failed`, plus `paused` (true when the action paused)
([analytics events](../reference/analytics-events.md)).

## Notes

- The picker's Fast-mode control is deliberately not wired for batch applies.
- A custom command is not offered as a target: a batch apply has no field for the command a custom
  backend needs; that stays with the bot editor.
- Phones and the terminal UI keep their per-bot editors; a batch UI there is a possible follow-up,
  not part of this change. Per the repo's cross-platform UI rule this desktop-only scope is
  documented here and in the change summary with that reason.
