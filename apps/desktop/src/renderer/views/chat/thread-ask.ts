import { fill } from '../../../shared/fill.ts'
import type { ThreadAsk } from '../../../shared/models.ts'
import { heldLevel } from '../../../shared/threads.ts'

/** What a thread's question still says after the thread's title: the app whose thread it is, the level the chat's answer
 * was lowered to, and that it is still at work; `failed` when it ended unanswered. */
export function threadAskLine(ask: ThreadAsk, tr: (s: string) => string): { failed: boolean; details: string[] } {
  const level = heldLevel(ask.held)
  const details = [
    ask.app?.label,
    level ? fill(tr('Answer held to {level}'), { level: tr(level) }) : null,
    ask.status === 'queued' || ask.status === 'working' ? tr('Working') : null,
  ]
  return { failed: ask.status === 'failed', details: details.filter((part) => part != null) }
}
