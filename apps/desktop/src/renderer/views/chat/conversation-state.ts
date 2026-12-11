import type { Bot, ConversationLink } from '../../../shared/models.ts'

/**
 * What the one line for a run of requests in a conversation says: its leading words and the state it still has to show
 * (null once everything was answered). `conversation`: the conversation itself, for a card waiting on the user in it.
 */
export function conversationSummary(links: ConversationLink[], conversation: Pick<Bot, 'waiting' | 'status'> | undefined) {
  const open = links.some((l) => l.status === 'queued' || l.status === 'sent')
  const attention = open && !!conversation && (conversation.waiting > 0 || conversation.status === 'needsYou')
  const failed = links.some((l) => l.status === 'failed' || l.status === 'cancelled')
  const lead = links.length > 1 ? '{count} messages with' : links[0]!.incoming ? 'Message from' : 'Messaged'
  return { lead, state: attention ? 'Waiting for you' : open ? 'Working' : null, attention, failed }
}
