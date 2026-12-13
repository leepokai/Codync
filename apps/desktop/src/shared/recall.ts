import type { Attachment, ReplyQuote } from './models.ts'
import { isBelow } from './compat.ts'

/** The first host that brings a queued message back to the message box (`recallQueued`). */
const RECALL_HOST = '2.59.1'

/** Whether the computer's host takes a queued message back for editing; an older one shows no Edit. */
export function canRecall(hostVersion: string | undefined): boolean {
  return !!hostVersion && !isBelow(hostVersion, RECALL_HOST)
}

/** Why the host kept the message: it went to the agent, Send now still waits on the agent, or it isn't there. */
export type RecallRefused = 'sent' | 'sending' | 'gone'

/** `recallQueued`'s answer: the message for the box (its files still on the computer), or why it can't come back. */
export interface RecallAnswer {
  text?: string
  attachments?: Attachment[]
  replyTo?: ReplyQuote
  pasted?: string[]
  refused?: RecallRefused
}

/** What a refusal says (a phrase to look up); the box stays as it was. */
export function refusalText(refused: RecallRefused): string {
  switch (refused) {
    case 'sent': return 'Already handed to the bot, too late to edit.'
    case 'sending': return 'Handing it to the bot. Try again in a moment.'
    case 'gone': return "That message isn't waiting anymore."
  }
}
