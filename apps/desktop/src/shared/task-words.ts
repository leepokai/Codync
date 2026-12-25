// What a task was handed out with and what was said about it since (the host's `taskWords`, host/src/chat/work/details.rs):
// its details on every client. The phones' `TaskWords`, the terminal's `sheets/task_words.rs`.

/** Who said it: the user, the task's bot, an outside app (`name`), or a routine. */
export interface Said {
  by: 'user' | 'bot' | 'app' | 'routine'
  name: string | null
  /** When (ms); null for what a computer kept before it kept that. */
  at: number | null
  text: string
}

export interface TaskWords {
  brief: Said
  /** Oldest first. */
  later: Said[]
}

const WHO: readonly string[] = ['user', 'bot', 'app', 'routine'] satisfies Said['by'][]

type Raw = Record<string, unknown>

/** Someone this app doesn't know reads as the task's bot. */
const said = (raw: Raw, text: unknown): Said => ({
  by: WHO.includes(String(raw.by)) ? (raw.by as Said['by']) : 'bot',
  name: typeof raw.name === 'string' && raw.name ? raw.name : null,
  at: typeof raw.at === 'number' && raw.at > 0 ? raw.at : null,
  text: typeof text === 'string' ? text : '',
})

export function parseTaskWords(raw: unknown): TaskWords {
  const words = (raw ?? {}) as Raw
  const later = Array.isArray(words.later) ? (words.later as (Raw | null)[]) : []
  return { brief: said(words, words.brief), later: later.flatMap((one) => (one ? [said(one, one.text)] : [])).filter((one) => one.text) }
}

/** Who said it, through `tr`: `bot` is the task's bot's name. */
export function saidBy(one: Said, bot: string, tr: (s: string) => string): string {
  if (one.by === 'user') return tr('You')
  if (one.by === 'routine') return tr('Routine')
  return (one.by === 'app' ? one.name : null) ?? bot
}
