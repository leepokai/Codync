---
description: Read when a group with bots of several computers behaves in a way its plan doesn't say, or before reporting or lifting a limit of it, for what each built part leaves open and where its code is.
---

# Limits of groups across computers

How such a group works is in [groups across computers](groups.md), in [the parts](groups.md#the-parts) numbered here. The limits of its files are in [files in a group across computers](group-files.md#limits).

## Limits of part 2

The code is `host/src/chat/group/across.rs` and `across/`; the calls are `group_join`, `group_turn`, `group_wait`, `group_stop` and `group_left` (the bot was taken out, or the group is gone).

- **Rules for one bot don't count.** A group is no bot of the owner's computer, so only a rule for all of that computer's agents, or for every computer, sets the level of its turns; with none, the network's default does.
- **With *Reach from anywhere* off** on the member's computer, it refuses every call of a group, but says why when it is asked how a bot stands. The rows and waiting cards stay there and work again once it is on, and the owner keeps the bot in the group ([part 3](#limits-of-part-3)); an Allow pressed meanwhile lets nothing in.
- **The 60 turns an hour are counted in memory**: a restart of the member's host starts the count again. A turn counts before it starts, so one that then fails to start uses one up.
- **An old declined card still counts**: a bot that was declined, then allowed, then taken out reads as `declined` to the owner, not `out`, while that card is kept. Asking again puts up a new card either way.
- **`group_left` answers that it is done also when the row couldn't be read**, so the owner may take a bot for removed that is still in the group there.
- The group's id, which the owner makes, has no length limit, unlike its name (cut at 80 characters) and a turn's id (64 bytes).

## Limits of part 3

The code is `host/src/chat/group/across/members.rs` (who they are, joining, leaving), `host/src/chat/rounds/away.rs` (their turns) and `host/src/chat/rounds/opening/elsewhere.rs` (what goes there). A group's bots of other computers are its `remoteMembers`, beside `members`: `createBot` and `updateBot` take each by its address (`{id: "reviewer@desk"}`), at most 20, and the host fills in the rest. The apps send them once the host offers other computers' bots ([in the apps](groups.md#in-the-apps)); no switch stands in front of the two methods. The user tags one by its name, or by its address where a bot here has the same name.

- **With *Reach from anywhere* off on the group's computer**, or its own relay in use, the bots of other computers stay in the group but get no turn, and the group says why at each.
- **With it off on the member's computer**, the same: its bot stays in the group, let in or still asked for, and gets no turn until that switch is on again.
- **A computer that is away as its bot is taken out, or as the group is deleted, isn't told again.** It learns it once it next reads the group: with none of its bots left there, the row goes.
- **A bot renamed on its computer keeps its old name in the group** until its computer is asked again: when the group is renamed, or a turn is refused.
- **Once a bot is taken out, the access rule for its computer no longer holds the owner's bots that read what it said.** Its messages keep the level its computer gave them.
- **A group can be left with nobody**: it may have bots of other computers alone, and the last one can be declined or its computer leave.
- **A Stop in the moment a turn is on its way out** may not reach the other computer. The bot there works on, and its answer isn't written.
- **The line that a bot takes part can come twice.** The group's computer can ask after it from two places at once (`invited`), and each answer adds the line. The bot is in the group once.
- **An export of the bots leaves them out**: the group's file names only the bots here, and a group with none here isn't in it.

## Limits of part 4

The code is `host/src/chat/group/across/telling.rs` (what the owner tells) and `reading.rs` (what the member's computer keeps and shows). The group's row there has `ownedBy`: `computer`, and `reach`: `connecting`, `here`, `away` (the owner doesn't answer; asked again every 10 seconds) or `refused` (it answers no or can't be understood, or *Reach from anywhere* is off on either; asked again every 5 minutes). Every catch-up brings that row again (`bots_json`), as the apps save it without its last message. They then read the newest 100 messages anew once the group is open.

- **After `refused`, new messages can take 5 minutes to come**, also once the switch is on again or the owner was updated. Older pages and a bot's search ask the owner at once.

## Limits of part 5

The code is `host/src/chat/group/across/writing.rs` (the member's computer) and `posting.rs` (the owner).

- **A message waits after 5 seconds without an answer.** It goes with the next answer to `group_follow`, so after `refused` that can take 5 minutes more.
- **A reaction and a Stop are never kept for later**: while the owner is away they fail, which can take 30 seconds to show. The owner takes them from a computer that has a bot in the group, whatever its access rules say.
- **A group or bot deleted while the owner is away isn't told again.** The owner learns it when that computer refuses the bot's next turn.
- **From its own chat a bot only posts there**: naming a member beside the group's address is refused.
- **A message there is at most 100,000 bytes long**, without its files. One with files always waits a moment, as the owner fetches them.

## Limits of part 7

The code is `apps/desktop/src/shared/groups-across.ts` (what the desktop reads and says), `use-group-bots.ts` in the desktop's `views/bots/`, and `host/src/tui/app/groups_across.rs` (the terminal UI). `apps/desktop/e2e/groups-across.spec.ts` walks both sides with a second host, on a sandbox started with `CODYNC_GROUPS_ACROSS=1 npm run dev -- --cdp --local-cloud`. CI starts no local cloud, so there it skips itself.

- **The desktop's New group chat sheet doesn't say which computers are away**; its group editor does, and so does the terminal UI's form.
- **In a group another computer has, the terminal UI's `/` menu still lists the skills** of the group's bots on this computer. The desktop's lists nothing there.

## Limits of part 8

The code is `GroupsAcross.swift`, `GroupsAcrossViews.swift` and `BotStore+GroupsAcross.swift` in the iPhone's Kit, and Android's `GroupsAcross.kt`, `GroupsAcrossViews.kt` and `HeldGroups.kt`, which holds such a group's messages in memory, no more of them than of any other chat. `apps/maestro/groups-across.yaml` walks both sides on either phone, with a second host, on a sandbox started as for part 7 and [in CI](../../guides/test-stack/phones-in-ci.md#the-flows-ci-runs).

- **New group chat doesn't say which computers are away** on either phone, as on the desktop; the group editor does.
- **Android shows "A bot on another computer takes part once you allow it there." more often**: in New group chat before such a bot is picked, and in the group editor. The iPhone and the desktop show it only in New group chat, once one is picked.
- **Unverified: the face of a bot on another computer in a real notification.** It needs a physical phone. A host test covers what the alert carries (`faces` in `host/src/remote/push.rs`).
