import { isQueued, isShown, type Entry } from '../../../shared/models.ts'
import { isUndelivered } from '../../../shared/groups-across.ts'
import { isTold } from '../../../shared/threads.ts'

/** One of the user's messages queued behind the bot's work. */
const waits = (e: Entry) => isQueued(e) && isShown(e)

/**
 * The user's messages waiting while the bot works, oldest first: the queue above the composer shows them instead of
 * the chat. An idle bot takes its next message at once, so the chat keeps showing that one (no flicker). One
 * for a group on another computer shows there whatever the bots do, until that computer has it.
 */
export function waitingMessages(entries: Entry[], botWorking: boolean): Entry[] {
  return entries.filter((e) => (botWorking && waits(e)) || isUndelivered(e))
}

/** The last of the user's own messages queued in `entries`: never one a thread was told, which isn't theirs to edit. */
export function lastQueued(entries: Entry[]): Entry | undefined {
  return entries.filter((e) => waits(e) && !isTold(e)).at(-1)
}

/** The chat's entries without the ones the queue shows. */
export function outsideQueue(entries: Entry[], botWorking: boolean): Entry[] {
  const queued = new Set(waitingMessages(entries, botWorking))
  return queued.size ? entries.filter((e) => !queued.has(e)) : entries
}
