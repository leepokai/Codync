# Shared spaces

A [group chat](groups-and-replies.md) that includes a bot on another computer in a
[codync-network](codync-network.md) is a shared space. Every computer that has a bot in it keeps the
same room: the roster, the name, the description, and the finished messages. Phones see it through
whichever of those computers they are paired with. Nothing in `cloud/` changes. Letters travel on
the network the computers already share.

One computer, the **origin**, runs the room turns, so two posts cannot start two turns. Any other
participating computer can still post and stop: it forwards that to the origin, and the origin
sends the result back. A bot always runs on its own computer, under that computer's access rules.
Its permission cards stay there.

## Words

- **Shared space**: a group (`kind: "group"`) with `sharedSpace` set. Its bot id is `space-<spaceId>`
  on every computer.
- **Origin**: the computer that created the space. It coordinates room turns. The name is
  `sharedSpace.origin`, that computer's name on the network.
- **Remote member**: a bot that does not run on this computer. The wire field is `remoteMembers`:
  `{address, name, computer, avatarColor, avatarShape}`. `address` is `handle@computer`, or
  `handle@computer.network` when that computer is in more than one network.
- **Canonical roster**: every member, local and remote, as `RemoteMember`s. Each host splits it into
  its own `members` (bot ids on this computer) and `remoteMembers` (everyone else).

## Data

`sharedSpace` is `{spaceId, network?, origin, editor?, version}`. `spaceId` is stable and the same
everywhere (at most 64 characters: letters, digits, `-`, `_`). `network` is the network id, or the
slot's name when the node has no id. `version` starts at 1 and goes up by one on each edit this
computer saves. `editor` is the computer name that wrote that version. A peer applies a sync when
its version is newer, or when the versions are equal and `editor` sorts later (case-insensitive;
an empty editor loses to any name). The same version from the same editor is a duplicate. `origin`
does not change after the space is created.

A remote member's face is hashed from its address (`RemoteMember::avatar_for`), so every client
draws the same one. `networkView` agents that can be picked carry `address`, `avatarColor`,
`avatarShape` and `kind`. Clients group the offered Codync bots (`kind` `codync`, or unset) by
computer, and show that computer online or offline.

The group methods are the ones in [groups](groups-and-replies.md#methods-post-apimethod-same-on-the-e2e-channel).
`createBot` with any `remoteMembers` prepares a space (`prepare_new`): the host must already be in
a network, and this computer must have a name there, or the call fails. `updateBot` that adds a
remote member to a local group promotes it the same way (`prepare_update`) and bumps `version`.
The canonical roster is at most 32. The name is at most 120 characters and the description 2,000.
An empty `remoteMembers` list is omitted on the wire, not sent as `[]`.

## Letters (`host/src/chat/group/space.rs`)

Sync does not wake an agent. Each letter is sent as `codync-group`
(`chat::group::remote::HANDLE`), with `wake` false. A roster sync, a transcript line and an
activity update set `meta.sync` true, so the network guard admits them as notices
(`admit_notice`) instead of the waking burst. A forwarded `post` leaves `sync` false: it starts
a room turn, so the guard admits it on the work budget (five, then one every two minutes). A
refusal of that budget is returned at once (`rate_limited`); the post is not held and tried
again, because Stop does not cancel that wait and a later delivery would start the room after
Stop. A post that still arrives as a notice is dropped (`work_limited`) and does not start
the room.
Inbound dispatch is `space::take`, before a remote group reply, from `chat::team::remote`.

`meta.codyncSpace` names the letter (`kind`, ids, `version`, `editor`, authors). The message text, and a
sync's name, description and roster, ride in the body. A body is at most 64 KiB (`MAX_BODY`), so a
longer text is split into parts (`part` / `parts`) and joined before it is applied. A buffer is
kept per network, sender and target, so one peer cannot plant a part into another's letter. A
later part that arrived under a different access drops the letter (`mixed_access`). A letter may
have at most 8 parts; a larger count is dropped before any buffer is allocated. An empty
message is one space in the body plus `emptyText`, because the wire refuses an empty body. Meta
stays under the 16 KiB limit.

| `kind` | Who sends it | What the receiver does |
|---|---|---|
| `sync` | A current participant that created, edited, or left | Applies name, description and roster when `(version, editor)` is newer. Deletes the local copy only when `deleted` is true and the sender is the origin. |
| `entry` | The origin, after a finished `user`, `agent` or `notice` line | Inserts it once (`add_entry_once`). A repeat is a no-op. Tool replies (`send_message`) are finished lines too, so they sync with the turn's own text. |
| `post` | A computer that is not the origin, when its user sends | The origin inserts the user line, broadcasts it, and starts the room turn. Admitted on the work budget, not the notice budget. |
| `stop` | A computer that is not the origin, when its user presses Stop | The origin stops the room, the same as a local Stop. |
| `activity` | The origin, when the room becomes busy or idle | Peers show that state, so Stop is available while the turn runs on another computer. |

An inbound `sync` for a space this computer already has is applied only when it arrived on that
space's network, the sender is still a participant, and `origin` is unchanged. The saved network
stays as it was: a network named in the letter does not replace it. A new space is
accepted only from its origin, on the network the letter names. A participant that is not the
origin can still edit the roster, but a computer that was not in the space yet ignores that
letter. The origin, once it has saved the edit, sends that computer the definition. With the
definition it sends the transcript already in the room, oldest first, so the new computer is not
left with an empty copy. A letter the receiver refuses because its notice budget is spent is
sent again after the wait that refusal names, so a long transcript is not dropped
(`rate_limited` only if it is still refused after that). A space the origin deleted is not
created again (`dissolved`). A computer that left on its own accepts a later definition from
that origin when the letter arrives on the network the space was saved with. The same origin
name on another network does not reopen it. The roster must be non-empty and at most 32. An
update that clears this computer's local members still applies: that is how a computer leaves. A sync that would create a space on a
computer that has none of the roster's bots is dropped (`no_local_member`). Creating or editing a
space also refuses more than 32 members, local and remote together, so a roster is not saved on
one computer and rejected on the others. Every remote member has to be on the space's network.
A member whose address names another network, including one this computer cannot reach just now,
is refused.

A `post`, `entry` or `stop` is accepted only when it arrived on the space's saved network. Computer
names are not unique across networks.

`entry` accepts only `user`, `agent` and `notice`. A `permission` or `question` card never crosses
a computer. Text is at most 256 KB. A `user` line keeps `senderComputer` and `senderAgent`. The
room shows a person as `user`. Quote authors are network addresses on the wire (`handle@computer`)
and local bot ids again on the computer that runs that bot, so a reply asks the quoted bot rather
than the whole room. A `post` or `entry` from a computer that is not the origin and not in the
roster is ignored. An `entry` that arrives before its `sync` is kept (up to 32) and applied when
the space is saved.

Letters to one computer leave on a single queue, in the order they were queued. A reply cannot
pass the user message it answers, and a transcript sent with a new computer's definition follows
that definition. The receiver stores `createdAt` from the origin, so the line's time is when it
was written there.

When the letter's access is a [ceiling](codync-network.md#ceilings-auto-and-ask), the receiver
holds the conversation (`conversation::hold`) before saving the line, so a later turn cannot read
those words at Allow. `Access::Deny` drops the letter. The post itself is admitted for one anchor
bot; before the origin asks each other local member it checks that member's own rule for the
sending computer and agent. Deny skips that member. A ceiling holds that member before it is asked.

## A remote member's turn (`host/src/chat/group/remote.rs`)

The origin runs the room as any [group](groups-and-replies.md#how-a-group-answers-hostsrcchatgrouprs-grok-bots-design)
does. A local member answers in its chat in the group. A remote member is asked with a waking
`codyncGroup` letter (`kind: "turn"`: the group's id, name and about, and the room prompt). A turn
letter that does not wake (`wake: false`, including one marked `sync`) is ignored and does not
start the side chat: that would spend the notice budget on agent work. The waking letter's
computer runs the bot in a hidden side row,
`groupchat-rgroup-<origin>-space-<spaceId>.<bot>` (`TurnKind::RemoteRoom`), under its own access
rules. A ceiling is written into the prompt as the
usual caution. Permission cards are titled for that group and stay on that computer; they are not
replicated.

The reply letter is `kind: "reply"` (`replied`, `pass`, `failed`, `cancelled`). A turn prompt or a
reply that would pass 64 KiB is shortened to fit the letter body, keeping the end of a prompt so
the turn line stays. The origin posts a
final reply or a pass into the room, and that save broadcasts it. Stop, or a newer user message,
cancels that remote request immediately (`kind: "cancel"`), and only that request, so a newer one already queued in the same side row keeps going. The computer running the turn also marks the space busy, so Stop shows there without waiting for the origin's activity letter. A peer that is offline gets an info notice in the room, and the queued
letter is dropped so it does not run when the computer comes back. If the letter already left the
outbox, a cancel follows it. A send that fails gets an error notice.

@-mentions are the group's, plus a remote member's full address. On the desktop, iPhone and Android
the picker shows that member's computer and inserts the address, so two bots named Lead do not both
get `@Lead`. The terminal has no picker; a typed address is what the host matches. The handle before `@` matches only
when it is not itself followed by `@`, so `@lead@laptop` does not also ask `lead@desk`. The first
word of a name matches only when no other member's name starts with that word, so `@Agent b` does
not also wake `Agent a`. The prompt that asks a remote member, and the prompt a local member gets, put names, the room
topic and the other participants inside `<codync_note kind="room_turn">`; the transcript stays in
`<group_chat>`.
A remote member's side row keeps the strictest access it has been held to, so a later letter at
Allow does not lift an earlier ceiling.

## Leaving and deleting

`deleteBot` on a computer that is not the origin removes only that computer's local bots, forgets
their chats in the group, and syncs the roster with `deleted: false`. The space stays for everyone
else, and the origin can invite that computer again: its local row was a departure, not a
deletion of the space. Deleting an ordinary bot that was a member does the same: `leave_groups` bumps `version` and
syncs, so peers stop listing and asking it. `deleteBot` on the origin syncs `deleted: true` and
remembers the space as dissolved. Each
peer stops the room, forgets its local members' chats there, and deletes its copy. A later
definition does not bring a dissolved space back.

## Who can be in one

A network does not require a shared Codync account. Computers join with a one-time invite
([codync-network](codync-network.md)). Bots from different people's computers can be in the same
space, and every remote member has to resolve to that one network. Each computer still enforces
its own allow, auto, ask and deny rules, and only that computer's owner sees its bots' approval
cards.

Files are not sent across computers. A shared space refuses a user attachment and a bot's
`send_file` before the message is saved. Text still syncs.

## In the apps

Creating or editing a group lists peer bots under their computer only when `hello.sharedSpaces` is
true. An older host omits that field. The picker then stays a local group and does not send
`remoteMembers`, because that host would ignore the field and create the group without those bots.
With any remote member the title is **Shared space** (a new one: **New shared space**), and the note says the room syncs over
codync-network. A remote author's name is shown as "Name · computer".

- Desktop: `apps/desktop/src/renderer/views/bots/NewBotView.tsx`, `GroupEditorView.tsx`,
  `views/chat/DetailsPanel.tsx`, `views/chat/ChatRows.tsx`; models in `src/shared/models.ts` and
  `src/shared/network.ts`.
- iPhone: `apps/ios/Kit/Sources/CodyncUI/Bots/NewBotView.swift`, `GroupEditorView.swift`,
  `Chat/ChatRows.swift`; `CodyncKit/Models/Bot.swift`, `Models/Network.swift`.
- Android: `apps/android/app/.../NewBotView.kt`, `GroupEditor.kt`, `ChatRows.kt`;
  `core/.../HostClient.kt`, `Network.kt`.
- Terminal: `host/src/tui/view/forms.rs` (`group_view`), `host/src/tui/app/group_form.rs`.

The phrases are in the shared catalogs (`apps/ios/Kit/Sources/CodyncKit/Resources/Languages/`).

## Analytics

`group_remote_turn` (`outcome`: `replied`, `pass`, `refused`, `offline`, `failed`, `cancelled`,
`timeout`, `passive`; `round`) and `shared_space_synced` (`kind`: `sync`, `entry`, `post`, `stop`, `unknown`;
`direction`: `outbound` or `inbound`; `outcome` as in
[analytics events](../reference/analytics-events.md)). No message text.

## Code

- `host/src/chat/group/space.rs`: prepare, roster, sync, entry broadcast, post and stop forwarding, `take`.
- `host/src/chat/group/remote.rs`: ask a remote member, run the inbound turn, cancel.
- `host/src/store/model.rs`: `SharedSpace`, `RemoteMember`.
- `host/crates/network/src/guard.rs`: `admit_notice`, used when `meta.sync` is true and the letter does not wake.
- `host/tests/network_e2e.rs`: `shared_space_syncs_roster_and_messages_across_two_computers`.
