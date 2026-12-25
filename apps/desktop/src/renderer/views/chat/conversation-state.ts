import type { Asked, Bot, ConversationLink, Entry, EntryData, RoundState } from '../../../shared/models.ts'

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

/** Everyone who talks there, named as the others may see it (a title the host hides never shows). */
export const sidesOf = (talk: Talk, bots: Bots): TalkSide[] =>
  (talk.conversation?.sides ?? []).map(({ id, name, bot }) => ({ id, name, bot: bots.get(bot ?? '') }))

/** What a conversation is called in one piece: two sides face each other, more are a list. */
export function talkName(talk: Talk, bots: Bots): string {
  const names = sidesOf(talk, bots).map((side) => side.name)
  return names.length < 2 ? talk.name : names.join(names.length === 2 ? ' ⇄ ' : ', ')
}

/** A conversation's tab: what it is about, else the side the panel isn't beside (`beside`: whose page that is, the
 * thread before its bot). A thread's own title isn't a topic: that thread's tab has it. */
export function tabName(talk: Talk, bots: Bots, beside: readonly string[]): string {
  const topic = talk.conversation?.topic
  if (topic && !talk.conversation!.threads.some((t) => t.title === topic)) return topic
  const sides = sidesOf(talk, bots)
  if (sides.length < 2) return talk.name
  const here = beside.find((id) => sides.some((side) => side.id === id)) ?? sides[0]!.id
  return `⇄ ${sides.filter((side) => side.id !== here).map((side) => side.name).join(', ')}`
}

/** Where a round stands, in words. */
export const STATE_WORDS: Record<RoundState, string> = {
  waiting: 'Waiting', answered: 'Answered', passed: 'Nothing to add', failed: 'Failed', done: 'Done', stopped: 'Stopped',
}

/** How a capsule shows where its round stands. `page`: the conversation, for a card in it that waits on the user. Each of
 * several says how it stands, so of all of them only what none of them says. */
export function capsuleState({ state, with: several }: ConversationLink, page: Pick<Bot, 'waiting'> | undefined) {
  const attention = state === 'waiting' && !!page && page.waiting > 0
  const said = !!several && state !== 'stopped'
  return {
    words: attention ? 'Waiting for you' : state && !said ? STATE_WORDS[state] : null,
    attention, waiting: state === 'waiting' && !attention && !said, failed: state === 'failed',
  }
}

/** The most names a capsule shows. */
const NAMES = 3

/** Whom a capsule of several names, how many more there are, and then how many of all have answered. */
export function namedIn(several: Asked[]): { shown: Asked[]; more: number; answered: number } {
  const answered = several.filter(({ state }) => state && state !== 'waiting').length
  return { shown: several.slice(0, NAMES), more: Math.max(0, several.length - NAMES), answered }
}

/** Whom a message on `chat` asks: nobody to name on a page of two, where it is the other one. */
export const askedBy = (chat: Pick<Bot, 'conversation'>, data: EntryData): Asked[] =>
  chat.conversation && (chat.conversation.sides?.length ?? 0) < 3 ? [] : data.request?.to ?? []

/** The mark of the other side of `link` in a chat or thread of the bot `owner`: its bot's, or a thread's own where that
 * bot is the reader's, whose mark is all over the chat already. Null for one that isn't on this computer. */
export function markOf({ work, bot, name }: ConversationLink, owner: string, bots: Bots): Bot | 'thread' | null {
  const side = bots.get(bot ?? '')
  if (work || (bot === owner && side?.name !== name)) return 'thread'
  return side ?? null
}
