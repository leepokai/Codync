import type { Bot, Conclusion, ConversationLink, Entry } from '../../../shared/models.ts'

/** The conversation a notice leads to, null for any other entry: a message of it, or what it settled on. */
export function conversationOf(e: Entry): string | null {
  if (e.kind !== 'notice' && !(e.kind === 'user' && e.data.from === 'host')) return null
  return e.data.conversation?.id ?? e.data.conclusion?.conversation ?? null
}

/** Whether `e` goes into the capsule `run` ends with: the same conversation's, until what it settled on closes it. */
export const joinsCapsule = (run: Entry[], e: Entry) =>
  !!conversationOf(e) && conversationOf(run[0]!) === conversationOf(e) && !run.at(-1)!.data.conclusion

const isOver = (l: ConversationLink) => l.status === 'failed' || l.status === 'cancelled'

/**
 * What the capsule of a run of entries says: who it is with, its leading words and the state it has to show (null when
 * there is nothing to say), and what it settled on. `conversation`: the conversation itself, for its level and a card
 * waiting on the user in it.
 */
export function capsule(entries: Entry[], conversation: Pick<Bot, 'waiting' | 'conversation'> | undefined) {
  const links = entries.flatMap((e) => e.data.conversation ?? [])
  const conclusion: Conclusion | null = entries.at(-1)?.data.conclusion ?? null
  const last = links.at(-1)
  const handed = links.find((l) => l.lead === 'handedOut')
  const open = links.some((l) => l.status === 'queued' || l.status === 'sent')
  const attention = open && !!conversation && conversation.waiting > 0
  // Handed out work stands as its task does; else one message that failed is worth a look.
  const failed = handed ? isOver(handed) : links.some(isOver)
  const one = links.length === 1 ? last! : null
  const asked = one?.lead === 'asked'
  const lead = handed ? 'Handed out'
    : links.length > 1 ? '{count} messages with'
      : asked ? (one!.incoming ? 'Asked by' : 'Asked')
        : !one || one.incoming ? 'From' : 'Messaged'
  const state = attention ? 'Waiting for you'
    : open ? 'Working'
      : failed ? 'Failed'
        : conclusion ? 'Settled'
          : asked && !one!.incoming && one!.status === 'completed' ? 'Answered' : null
  return {
    lead, count: links.length, state, attention, failed, working: open && !attention,
    name: conversation?.conversation?.counterparts?.[entries[0]!.botId] ?? last?.name ?? conclusion?.from ?? '', app: last?.app?.label ?? null,
    level: conclusion?.level ?? conversation?.conversation?.level ?? null, conclusion,
  }
}
