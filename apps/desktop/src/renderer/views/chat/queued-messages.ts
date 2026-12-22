import { isShown, type Entry } from '../../../shared/models.ts'
import { isTold } from '../../../shared/threads.ts'

/** One of the user's messages queued behind the bot's work. */
const waits = (e: Entry) => e.kind === 'user' && e.data.status === 'queued' && isShown(e)

/**
 * The user's messages waiting while the bot works, oldest first: the queue above the composer shows them instead of
 * the chat. An idle bot takes its next message at once, so the chat keeps showing that one (no flicker).
 */
export function waitingMessages(entries: Entry[], botWorking: boolean): Entry[] {
  return botWorking ? entries.filter(waits) : []
}

/** The last of the user's own messages queued in `entries`: never one a thread was told, which isn't theirs to edit. */
export function lastQueued(entries: Entry[]): Entry | undefined {
  return entries.filter((e) => waits(e) && !isTold(e)).at(-1)
}

/** The chat's entries without the ones the queue shows. */
export function outsideQueue(entries: Entry[], botWorking: boolean): Entry[] {
  return botWorking ? entries.filter((e) => !waits(e)) : entries
}
