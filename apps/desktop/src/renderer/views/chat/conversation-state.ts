import type { Bot, ConversationLink, Entry, RoundState } from '../../../shared/models.ts'

/** The conversation an entry is the capsule of. Null for one that isn't a notice or words the host put in a thread. */
export const linkOf = (e: Entry): ConversationLink | null =>
  (e.kind === 'notice' || (e.kind === 'user' && e.data.from === 'host') ? e.data.conversation : null) ?? null

/** Whether a talk is over and brought nothing here, so it goes into the one line such talks in a row fold into. */
export const foldsAway = ({ work, brought, state }: ConversationLink) => !work && !brought && state !== 'waiting'

/** A side of a conversation as its page names it: `bot`, whose avatar marks it (a thread's is its bot's), is undefined
 * for one that isn't on this computer. */
export interface TalkSide { id: string; name: string; bot: Bot | undefined }

type Bots = ReadonlyMap<string, Bot>
type Talk = Pick<Bot, 'name' | 'members' | 'conversation'>

const threadIn = ({ conversation }: Pick<Bot, 'conversation'>, id: string) => conversation?.threads.find((t) => t.id === id)

/** The bot of the side `id`: itself, or a thread's. */
export const sideBot = (talk: Pick<Bot, 'conversation'>, id: string, bots: Bots): Bot | undefined =>
  bots.get(id) ?? bots.get(threadIn(talk, id)?.botId ?? '')

/** Whether the sides are of two bots, so a thread's title alone doesn't say whose it is. A group's members always are. */
export const twoBots = (talk: Pick<Bot, 'members' | 'conversation'>) =>
  !talk.conversation || !!talk.conversation.peer || new Set(talk.members.map((id) => threadIn(talk, id)?.botId ?? id)).size > 1

/** Both sides, named as each may be seen by the other (a title the host hides never shows); null for a host before 2.65,
 * which only names the pair. */
export function sidesOf(talk: Talk, bots: Bots): [TalkSide, TalkSide] | null {
  const [first = '', second = ''] = talk.members
  const { counterparts, peer } = talk.conversation ?? {}
  const left = peer ? bots.get(first)?.name ?? threadIn(talk, first)?.title : counterparts?.[second]
  const right = peer ? peer.name : counterparts?.[first]
  if (!left || !right) return null
  return [
    { id: first, name: left, bot: sideBot(talk, first, bots) },
    { id: peer?.id ?? second, name: right, bot: peer ? undefined : sideBot(talk, second, bots) },
  ]
}

/** What a conversation is called in one piece: its sides, or the pair's name. */
export const pairName = (talk: Talk, bots: Bots) => sidesOf(talk, bots)?.map((side) => side.name).join(' ⇄ ') ?? talk.name

/** A conversation's tab: what it is about, else the side the panel isn't beside (`beside`: whose page that is, the
 * thread before its bot). A thread's own title isn't a topic: that thread's tab has it. */
export function tabName(talk: Talk, bots: Bots, beside: readonly string[]): string {
  const topic = talk.conversation?.topic
  if (topic && !talk.conversation!.threads.some((t) => t.title === topic)) return topic
  const sides = sidesOf(talk, bots)
  if (!sides) return talk.name
  const here = beside.find((id) => sides.some((side) => side.id === id))
  return `⇄ ${(here === sides[1].id ? sides[0] : sides[1]).name}`
}

/** Where a round stands, in words. */
export const STATE_WORDS: Record<RoundState, string> = {
  waiting: 'Waiting', answered: 'Answered', passed: 'Nothing to add', failed: 'Failed', done: 'Done', stopped: 'Stopped',
}

/** How a capsule shows where its round stands. `page`: the conversation, for a card in it that waits on the user. */
export function capsuleState({ state }: ConversationLink, page: Pick<Bot, 'waiting'> | undefined) {
  const attention = state === 'waiting' && !!page && page.waiting > 0
  return {
    words: attention ? 'Waiting for you' : state ? STATE_WORDS[state] : null,
    attention, waiting: state === 'waiting' && !attention, failed: state === 'failed',
  }
}

/** The mark of the other side of `link` in a chat or thread of the bot `owner`: its bot's, or a thread's own where that
 * bot is the reader's, whose mark is all over the chat already. Null for one that isn't on this computer. */
export function markOf({ work, bot, name }: ConversationLink, owner: string, bots: Bots): Bot | 'thread' | null {
  const side = bots.get(bot ?? '')
  if (work || (bot === owner && side?.name !== name)) return 'thread'
  return side ?? null
}
