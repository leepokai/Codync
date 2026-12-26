import { compactCount } from '../../../shared/compact-count.ts'
import type { Answering, Entry, Subagent } from '../../../shared/models.ts'

/** What the running turn has done so far, in order: the steps the working indicator unfolds. The running turn is the
 * newest one; a queued message already holds the next. */
export function workingSteps(entries: Entry[]): Entry[] {
  const turn = entries.reduce((t, e) => (e.data.status === 'queued' ? t : Math.max(t, e.turn)), -1)
  return entries.filter((e) => e.turn === turn && isWorkingStep(e))
}

/** What the side `one` of a group has done in the turn it is in. */
export const stepsOf = ({ id, startedAt }: Answering, entries: Entry[]): Entry[] =>
  startedAt ? entries.filter((e) => e.data.author === id && e.createdAt >= startedAt && isWorkingStep(e)) : []

/** Thinking, narration, a tool call or a plan; never the bot's bookkeeping, nor a call the host didn't flag. */
export function isWorkingStep(e: Entry): boolean {
  switch (e.kind) {
    case 'thought':
      return !!e.data.text?.trim()
    case 'agent':
      return !e.data.final && !isPass(e.data.text)
    case 'tool':
      return e.data.bookkeeping === false
    case 'plan':
      return true
    default:
      return false
  }
}

/** Steps with each subagent's steps right under the call that launched it (`parent`, in the same turn), `depth`
 * deeper. A step whose launch isn't among them stays where it is. */
export function nestedSteps(steps: Entry[]): { entry: Entry; depth: number }[] {
  // A call is known by its turn and id: a launch is looked for in its own turn only.
  const key = (e: Entry, id?: string) => `${e.turn}:${id}`
  const ids = new Set(steps.filter((e) => e.data.toolCallId).map((e) => key(e, e.data.toolCallId)))
  const launched = (e: Entry) => !!e.data.parent && e.data.parent !== e.data.toolCallId && ids.has(key(e, e.data.parent))
  const children = new Map<string, Entry[]>()
  for (const e of steps) {
    if (!launched(e)) continue
    const list = children.get(key(e, e.data.parent))
    if (list) list.push(e)
    else children.set(key(e, e.data.parent), [e])
  }
  const out: { entry: Entry; depth: number }[] = []
  const visit = (entry: Entry, depth: number) => {
    out.push({ entry, depth })
    for (const child of children.get(key(entry, entry.data.toolCallId)) ?? []) visit(child, depth + 1)
  }
  for (const e of steps) if (!launched(e)) visit(e, 0)
  return out
}

/** A subagent's launch, quietly: its kind, then the tokens it used and how long it ran once it finished, or that it
 * runs in the background. Nothing while a foreground one runs. */
export function subagentLine(s: Subagent | undefined, tr: (key: string) => string): string | null {
  if (!s || (!s.background && s.tokens === undefined)) return null
  // eslint-disable-next-line interface/text -- the agent's own name for its kind of subagent
  const parts = s.kind ? [s.kind] : []
  if (s.background) parts.push(tr('in background'))
  if (s.tokens !== undefined) parts.push(tr('{tokens} tokens').replaceAll('{tokens}', () => compactCount(s.tokens!)))
  if (s.durationMs !== undefined) parts.push(duration(s.durationMs, tr))
  return parts.join(' · ')
}

/** 6 s, 2 min. */
function duration(ms: number, tr: (key: string) => string): string {
  const s = Math.max(1, Math.round(ms / 1000))
  return s < 60 ? tr('{count} s').replaceAll('{count}', () => String(s)) : tr('{count} min').replaceAll('{count}', () => String(Math.round(s / 60)))
}

/** No text, or a pass the host keeps out of the chat (`is_pass` in host/src/chat/group.rs). */
function isPass(text = ''): boolean {
  const t = text.trim().replace(/^[".*]+|[".*]+$/g, '').toLowerCase()
  return t === '' || t === '(pass)' || t === 'pass'
}
