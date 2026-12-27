// A member bot's task in a group chat: when a bot starts a task with `add_task` from its chat in a group, the group
// shows the host's line about it (`data.groupTask` on the member's agent entry) as it starts; how it ended only when the
// member said nothing of its report there. `data.text` keeps an English fallback for clients before it.

import { fill } from './fill.ts'

export type GroupTaskStatus = 'started' | 'done' | 'failed' | 'stopped'

/** `data.groupTask`: the member bot, its task in that bot's box, the task's title, and how it stands. */
export interface GroupTask {
  bot: string
  task: string
  title: string
  status: GroupTaskStatus
  /** What its thread reported, or the computer's words for why it didn't finish, on ending. */
  summary?: string
}

const STATUSES: readonly string[] = ['started', 'done', 'failed', 'stopped'] satisfies GroupTaskStatus[]

const HEADS: Record<GroupTaskStatus, string> = {
  started: 'Started: {title}',
  done: 'Finished: {title}',
  failed: "Couldn't finish: {title}",
  stopped: 'Stopped: {title}',
}

/** `data.groupTask` as sent, or null when absent or one this app can't read (its entry then shows `data.text`). */
export function groupTaskOf(raw: unknown): GroupTask | null {
  if (!raw || typeof raw !== 'object') return null
  const { bot, task, title, status, summary } = raw as Record<string, unknown>
  if (typeof bot !== 'string' || !bot || typeof task !== 'string' || !task || typeof title !== 'string') return null
  if (typeof status !== 'string' || !STATUSES.includes(status)) return null
  return { bot, task, title, status: status as GroupTaskStatus, ...(typeof summary === 'string' && summary ? { summary } : {}) }
}

/** The message's lines: its first one in the user's language with the title filled in after translating, and the
 * summary below it as it came (null without one). */
export function groupTaskLines(task: GroupTask, tr: (text: string) => string): { head: string; summary: string | null } {
  // Why one failed or was stopped is the computer's to say, what one came to its bot's.
  const summary = task.summary ?? null
  return { head: fill(tr(HEADS[task.status]), { title: task.title }), summary: summary && task.status !== 'done' ? tr(summary) : summary }
}

/** What a tap on the line opens: the member's thread on the task while the task is in its box, else the member's chat;
 * nothing once the member is gone (`work`: the member's tasks, undefined without the member). */
export type GroupTaskTarget = 'thread' | 'chat' | null

export function groupTaskTarget(task: GroupTask, work: readonly { id: string }[] | undefined): GroupTaskTarget {
  if (!work) return null
  return work.some((t) => t.id === task.task) ? 'thread' : 'chat'
}
