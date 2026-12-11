import type { Bot } from '../../../shared/models.ts'

/** Where a request between bots stands, in the words its row shows (translated by the view). */
export function conversationState(status: string, conversation: Pick<Bot, 'waiting' | 'status'> | undefined) {
  const open = status === 'queued' || status === 'sent'
  const attention = open && !!conversation && (conversation.waiting > 0 || conversation.status === 'needsYou')
  const state = open
    ? attention ? 'Waiting for you' : 'Working'
    : status === 'completed' ? 'Replied' : status === 'failed' ? "Didn't complete" : 'Cancelled'
  return { open, state, attention, failed: status === 'failed' }
}
