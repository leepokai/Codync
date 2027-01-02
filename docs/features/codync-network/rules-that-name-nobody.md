---
description: Read when changing how the apps show a network's rule whose computer or bot is gone (`missing` in `networkView`), or when a rule that looks right lets nobody in.
---

# Rules that name nobody

A [network's rule](../codync-network.md#access-rules) names a computer by its name and a bot by its address. The rule
stays when either goes: a computer leaves the network, or joins it again under another name, and a bot is deleted. It
then matches nobody. Whom it was made for gets what the next rule that matches says, or the network's default.

**Codync leaves such a rule alone.** It never moves it to the new name, deletes it or changes its level, and the default
stays as it is. A removed computer's name is never given out again, so the rule can't come to hold another computer by
chance, and one that joins again gets none of the old one's rights before the user says so.

**The host says which part names nobody**, each time a client asks for the network's state or something in it changes:
a rule in `networks[].rules[]` has `missing` then (`missing` in `host/src/network/api.rs`), for the first of these that
is so.

| `missing` | When | What the apps say |
| --- | --- | --- |
| `fromComputer` | The network has no computer of that name | No effect: laptop isn't in this network. |
| `toAgent` | No bot or session here goes by that address, also when one did until it was renamed | No effect: no bot here is called reviewer. |
| `fromAgent` | Its computer offers others, and not this one | laptop offers no bot called lead. |

The last says no more than that, because the rule may still hold somebody: a bot with *Offered to the network* off isn't
in what its computer tells, yet it writes to the bots here. Calling a Deny for it without effect could get the rule
deleted. `*` is anyone, so it is never missing, and neither is a bot of a computer that told of none: that one may not
have been heard from yet.

**The apps** show the words with the rule: in a caption under it on the desktop (`RuleWords` in `NetworkCard.tsx`) and
the phones (`NetworkPage`), and after it in the terminal UI's network sheet (`rule_text` in
`host/src/tui/manage/network_rules.rs`). The rule keeps its own color: amber is for what needs the user, and this needs
nothing. An older host sends no `missing`, and a word a client doesn't know shows nothing.

End to end: `a_rule_for_a_computer_or_a_bot_that_is_gone_says_so_and_stays` (`host/tests/network_e2e.rs`),
`apps/desktop/e2e/network-rules.spec.ts` and the phones' `network-rules.yaml`.
