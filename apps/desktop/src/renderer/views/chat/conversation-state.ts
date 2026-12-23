import type { Bot, Conclusion, ConversationLink, Entry, RoundReport } from '../../../shared/models.ts'

/** The conversation an entry leads to: a message of it, or what it settled on. Null for one that isn't a notice or words
 * the host put in a thread. */
export function conversationOf(e: Entry): string | null {
  if (e.kind !== 'notice' && !(e.kind === 'user' && e.data.from === 'host')) return null
  return e.data.conversation?.id ?? e.data.conclusion?.conversation ?? null
}

/** Whether `e` goes into the capsule `run` ends with: the same conversation's, until what it settled on closes it. */
export const joinsCapsule = (run: Entry[], e: Entry) =>
  !!conversationOf(e) && conversationOf(run[0]!) === conversationOf(e) && !run.at(-1)!.data.conclusion

/** The message of its page a capsule opens at: the one that has what it settled on, else where its run begins there. */
export function anchorOf(entries: Entry[]): string | undefined {
  const { conclusion, conversationAnchor } = entries.at(-1)!.data
  return (conclusion && conversationAnchor) ?? entries.find((e) => e.data.conversationAnchor)?.data.conversationAnchor
}

/**
 * The side a capsule names, whose mark it shows: undefined for one that isn't on this computer. `owner`: the bot whose
 * chat or thread it is in. A thread that isn't a side itself is there through its bot: what it asked in that bot's
 * conversation the bot answered, and what the bot wrote for it went to the other side.
 */
export function otherSide(entries: Entry[], { members, conversation }: Pick<Bot, 'members' | 'conversation'>, owner: string): string | undefined {
  const lane = entries[0]!.botId
  const side = members.includes(lane) ? lane : owner
  const answered = side !== lane && !conversation?.peer
    && entries.some(({ data: { conversation: link } }) => link?.incoming || link?.lead === 'asked')
  return answered ? owner : members.find((member) => member !== side)
}

const isFailed = (l: ConversationLink) => l.status === 'failed'
const isStopped = (l: ConversationLink) => l.status === 'cancelled'

/**
 * What the capsule of a run of entries says: who it is with, its leading words (null once it settled: it says what it
 * was about instead) and the state it has to show (null when there is nothing to say), and what it settled on.
 * `conversation`: the conversation itself, for its level and a card waiting on the user in it.
 */
export function capsule(entries: Entry[], conversation: Pick<Bot, 'waiting' | 'conversation'> | undefined) {
  const links = entries.flatMap((e) => e.data.conversation ?? [])
  const conclusion: Conclusion | null = entries.at(-1)?.data.conclusion ?? null
  const last = links.at(-1)
  const handed = links.find((l) => l.lead === 'handedOut')
  // A report that came home alone is of handed out work too.
  const work = !!handed || conclusion?.conversation === ''
  const open = links.some((l) => l.status === 'queued' || l.status === 'sent')
  const settled = !!conclusion && !open
  const attention = open && !!conversation && conversation.waiting > 0
  // Handed out work stands as its task does; else one message that failed is worth a look.
  const failed = handed ? isFailed(handed) : links.some(isFailed) || !!conclusion?.failed
  const stopped = handed ? isStopped(handed) : !failed && !conclusion && links.some(isStopped)
  const one = links.length === 1 ? last! : null
  const asked = one?.lead === 'asked'
  const lead = settled ? null
    : handed ? 'Handed out'
      : links.length > 1 ? '{count} messages with'
        : asked ? (one!.incoming ? 'Asked by' : 'Asked')
          : !one || one.incoming ? 'From' : 'Messaged'
  const state = attention ? 'Waiting for you'
    : open ? 'Working'
      : failed ? 'Failed'
        : stopped ? 'Stopped'
          : conclusion ? (work ? 'Done' : 'Settled')
            : asked && !one!.incoming && one!.status === 'completed' ? 'Answered' : null
  return {
    lead, count: links.length, state, attention, failed, working: open && !attention,
    name: conversation?.conversation?.counterparts?.[entries[0]!.botId] ?? last?.name ?? conclusion?.from ?? '', app: last?.app?.label ?? null,
    // Handed out work is named by its task already.
    topic: settled && !work ? conclusion.topic ?? null : null,
    level: conclusion?.level ?? conversation?.conversation?.level ?? null, conclusion,
  }
}

/** What one exchange came to: both sides' conclusions of it on one card, as its title and each part's own line read. */
export interface ConclusionCard {
  /** Null: the card is called Conclusion. */
  topic: string | null
  failed: boolean
  parts: {
    report: RoundReport
    /** Said again under the title only where it differs from it. */
    topic: string | null
    /** Its words are those of the message above it. */
    same: boolean
  }[]
}

/** The cards of the conclusions kept on a message (`above`: its text), one for each exchange. */
export function conclusionCards(reports: RoundReport[], above?: string): ConclusionCard[] {
  const rounds = new Map<number, RoundReport[]>()
  for (const report of reports) rounds.set(report.through, [...(rounds.get(report.through) ?? []), report])
  return [...rounds.values()].map((round) => {
    const topic = round.find((r) => r.topic)?.topic ?? null
    return {
      topic,
      failed: round.some((r) => r.failed),
      parts: round.map((report) => ({
        report,
        topic: report.topic && report.topic !== topic ? report.topic : null,
        same: report.text.trim() === above?.trim(),
      })),
    }
  })
}

/** The card of a conclusion with no page to open, which its capsule shows in place. */
export const cardOf = ({ to, from, topic, level, text }: Conclusion, failed: boolean): ConclusionCard =>
  conclusionCards([{ home: '', to, from, topic, level, text, failed, through: 0 }])[0]!
