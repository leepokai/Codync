---
description: Read before you change who answers in a group or on a page of three, how several are asked at once, a group's limits, or how the apps show those that answer, for what was decided while it was built and why.
---
# Several recipients and groups: decided while building it

By the plan's [five rules](../unified-conversations.md#five-rules), with the simplest answer that is the same
everywhere. How it works: [who answers](../../features/groups-and-replies.md#who-answers), [a member in a
group](../../features/groups-and-replies.md#a-member-in-a-group), [bot collaboration](../../features/bot-collaboration.md).

## Who answers the user

| Question | Answer | Why |
|---|---|---|
| Whom does a message wake that tags nobody? | The one whose card waits there, else the last that spoke, else the first in the list. When it passes or fails, the next in the list | The words are most likely for that one, and the user is never left without an answer |
| Does a reaction count as having spoken? | Yes | It is an answer |
| Several tagged? | Those alone. The one tagged last waits, reads the others and sums up | The user's choice; [the test](../../design/agent-collaboration-research/our-own-test.md) supports it |
| `@all` beside a name? | Everybody, and the named one sums up. Without a name, the one that would answer if nobody were tagged | The same rule: tagged last, goes last |
| Answering a member's message and tagging others? | The answered one counts as tagged before anything typed. Typed too, it stands where it was typed | Typing is the clearer choice, and there is one order for both ways |
| One tagged twice? | Stands where it was tagged last | Whoever types `@all @Bo … @Bo` means Bo |
| Is this for groups only? | No, for every page where the user writes | One rule for every page |
| Who takes over when the one that sums up fails? | Nobody. The answers stay, and the user tags somebody | Two that sum up would be one too many, and the answers are all there |
| How long does it wait for the others? | Ten minutes. A later answer still shows | An agent can hang |
| A question one of the first ones puts to the last? | Starts no turn. The last one reads it with the answer | It speaks last anyway |
| An `@` in a bot's answer? | Wakes nobody, also when it is quoted | Bots ask with `send_message` |
| New words while they answer? | Interrupt nobody and go before what hasn't started. Whom they wake doesn't depend on who was asked before | The newest words are the ones the user waits on, and nothing already asked is lost |
| One message of the user answers cards of several? | Each gets the answer to its own | It is one message to all of them |
| When nobody has anything to add? | One quiet line says so | Silence would look like a fault |

## Several asked by a bot

| Question | Answer | Why |
|---|---|---|
| How do `to` and one page fit? | A list, or addresses with commas between. Whoever is on the page is asked there; the others on a page of the sender and them | Whoever is asked reads what it was asked beside |
| Several from outside at once? | They share one page of their own set. Deleting one of them deletes that page, as with two | One page for each set of participants |
| When does the asker go on? | Once, when all of them have answered, passed or failed | One turn instead of several |
| `group:<id>` alone? | Puts the words there and wakes nobody. Its round opens and is over at once | It is a place |
| `group:` of the page it writes on? | Changes nothing: whoever is asked there is asked as without it | It is where the words go anyway |
| One of several can't be asked? | The others are, and the bot is told which one wasn't and why | The rest of the question still stands |
| When is it refused? | When the user closed the way to it by the bot's own row, and for a thread an outside app started | The user's rules, and they let that app talk to the bot, not to its groups |
| A thread that asks in a group? | Gets the answer as it came | Its fork there is its bot's, so nobody would hand it on |
| `send_message` back to whoever asked, within the turn? | Is the answer | The same as everywhere |

## In a group

| Question | Answer | Why |
|---|---|---|
| Do questions within a group leave capsules in the members' chats? | No, and no copy of a card either. Only a chat that asked from outside gets one | The user reads the group |
| Do its sessions go on over rounds? | No. Each round starts new forks, which read the last records | The same as every page, and a session no longer grows without end |
| A report or follow-up while others answer? | Waits its turn, and wakes the one it is for alone | Nobody else asked for it |
| And when that one left, or the user pressed Stop? | A report goes to its own chat, and so does a follow-up that comes due after its bot left. After Stop a follow-up is off | Nothing done is lost, and what the user stopped stays stopped |
| What does the limit on replies count? | Answers since the user last wrote, running ones too. One place is kept for the one that sums up | Those that start at once would otherwise all pass it |
| Does a new round count from zero? | No, only the user's next message does | Else each report would lift the user's limit |
| May a bot hidden from others take part? | In a group the user put it in, it asks and is asked like any member. Elsewhere it stays hidden | The user made the group with it |
| And the limit on rounds? | How deep a chain of questions goes. The answer to the user is the first round. Reports, follow-ups, a look by the watchdog and a choice on a card aren't refused | The user's limit is on bots that keep asking each other |
| Did the notifications change? | No | A new kind of push is the user's to decide |

## In the apps

| Question | Answer | Why |
|---|---|---|
| Who names the sides? | The host: `conversation.sides`, `answering`, `request.to`, `conversation.with` carry the name to show | A client can't know which names it may show |
| What shows who is at work? | A line for each side that answers, "Sums up at the end" on the one that goes last, "Waiting" on others to come | One line for "somebody" hid the rest |
| When are recipients shown? | In a group and on a page of three or more. A mark beside a name only while it waits, passed or failed | On a page of two the other one is obvious |
| How many names fit in a capsule? | Three, each with its state; from four on "+N · answered/total". Phones show faces only from three | The topic keeps its room |
| When is there a line of steps? | With *Show thinking details* on, in a group and on a page. Steps of a turn that ended without an answer are left out | The setting already says whether the user wants steps |
