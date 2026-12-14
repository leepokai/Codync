// Plan threads (host/src/chat/work/plan/, docs/plans/plan-threads.md): a thread the user plans in with an agent held
// read only, whose plan is saved in versions (`readPlan`) and turned into working threads by its start card or `/start`.
// What a plan's or a working thread's row adds to `work.ts`'s task, and what the thread page reads from it.

import { fill } from './fill.ts'
import type { WorkTask } from './work.ts'

type Translate = (text: string) => string

/** What keeps a plan thread from changing anything: the agent's own read-only mode with Codync's check, Codync
 * answering every request, a throwaway copy of the folder, or the OS sandbox (the agent in its usual mode). */
export type PlanHold = 'mode' | 'gate' | 'copy' | 'sandbox'

/** A saved version of a plan: its number, first heading and when it was saved. */
export interface PlanVersion {
  version: number
  title: string
  savedAt: number
}

/** What a work row says of plans, spread into its task; each left out when the row doesn't say it (an older host's). */
export interface PlanFields {
  /** A plan thread's row. */
  kind?: 'plan'
  /** The plan's latest version, once one was saved. */
  planDoc?: PlanVersion
  /** On a plan: the working threads started from it (task ids). */
  started?: string[]
  /** On a working thread: the plan it was started from, and the version. */
  fromPlan?: { task: string; version: number }
  /** On a plan: what keeps it read only. */
  hold?: PlanHold
  /** On a plan: why the OS sandbox doesn't hold it on this computer (the host's words, with a fix where there is one). */
  sandboxReason?: string
  /** On a plan: its start card is open (its status reads `needsYou` then). */
  startCard?: boolean
  /** On a plan: its turn ended but no work started from it yet, so it is still open, never done (the host's word). */
  planOpen?: boolean
}

const HOLDS: readonly string[] = ['mode', 'gate', 'copy', 'sandbox'] satisfies PlanHold[]

const versionOf = (raw: unknown): PlanVersion | null => {
  const v = raw as Partial<PlanVersion> | null | undefined
  return v && typeof v.version === 'number' ? { version: v.version, title: typeof v.title === 'string' ? v.title : '', savedAt: typeof v.savedAt === 'number' ? v.savedAt : 0 } : null
}

/** A work row's plan fields: a part that doesn't read is left out, a kind this app doesn't know reads as ordinary work. */
export function planFieldsOf(row: Record<string, unknown>): PlanFields {
  const doc = versionOf(row.planDoc)
  const started = Array.isArray(row.started) ? row.started.filter((id): id is string => typeof id === 'string') : []
  const from = row.fromPlan as { task?: unknown; version?: unknown } | null | undefined
  return {
    ...(row.kind === 'plan' ? { kind: 'plan' as const } : {}),
    ...(doc ? { planDoc: doc } : {}),
    ...(started.length ? { started } : {}),
    ...(typeof from?.task === 'string' && typeof from.version === 'number' ? { fromPlan: { task: from.task, version: from.version } } : {}),
    ...(typeof row.hold === 'string' && HOLDS.includes(row.hold) ? { hold: row.hold as PlanHold } : {}),
    ...(typeof row.sandboxReason === 'string' && row.sandboxReason ? { sandboxReason: row.sandboxReason } : {}),
    ...(row.startCard === true ? { startCard: true } : {}),
    ...(row.planOpen === true ? { planOpen: true } : {}),
  }
}

export const isPlan = (task: Pick<WorkTask, 'kind'>) => task.kind === 'plan'

/** A plan the user hasn't started work from yet: it lists with the threads that run, not with the ended ones. */
export const isOpenPlan = (task: Pick<WorkTask, 'planOpen'>) => task.planOpen === true

/** An open plan's row line, between its turns. */
export const PLAN_OPEN_LINE = 'Planning'

/** The line under a plan thread's title. */
export const PLAN_READ_ONLY = 'Planning · read only'

/** What the read-only line explains on a click: what holds the agent (the agent's mode, when the host doesn't say). */
export function holdText(hold: PlanHold | undefined): string {
  switch (hold) {
    case 'gate':
      return 'Codync answers every request it makes: only reading and read-only commands go through.'
    case 'copy':
      return "This agent can't be held read only, so it works on a throwaway copy of the folder; nothing it changes reaches your files."
    case 'sandbox':
      return 'The OS sandbox keeps it from changing your files, and the agent works in its usual mode.'
    default:
      return "The agent's read-only mode and Codync's check keep it from changing anything."
  }
}

/** The line a plan thread adds where the OS sandbox doesn't hold it on this computer: why, translated around the host's reason. */
export function unisolatedText(task: Pick<PlanFields, 'sandboxReason'>, tr: Translate): string | null {
  return task.sandboxReason ? fill(tr("Plan threads aren't isolated by the OS sandbox on this computer: {reason}"), { reason: task.sandboxReason }) : null
}

/** One line under a thread's title that opens another thread: a plan's working thread, or a working thread's plan. */
export interface PlanLink {
  taskId: string
  text: string
}

/** A plan's `Working · <title>` per working thread started from it, or a working thread's `From plan · <title> · v3`;
 * a thread no longer in `work` is left out (its title isn't known). */
export function planLinks(task: WorkTask, work: readonly WorkTask[], tr: Translate): PlanLink[] {
  const title = (id: string) => work.find((t) => t.id === id)?.title
  const working = (task.started ?? []).flatMap((id) => {
    const of = title(id)
    return of === undefined ? [] : [{ taskId: id, text: fill(tr('Working · {title}'), { title: of }) }]
  })
  const from = task.fromPlan
  const plan = from ? title(from.task) : undefined
  return from && plan !== undefined ? [...working, { taskId: from.task, text: fill(tr('From plan · {title} · v{version}'), { title: plan, version: String(from.version) }) }] : working
}

/** A plan as `readPlan` gives it: the version asked (or the latest), its Markdown, and every version, newest first. */
export interface PlanText extends PlanVersion {
  text: string
  versions: PlanVersion[]
}

export function normalizePlanText(raw: unknown): PlanText {
  const r = (raw ?? {}) as Record<string, unknown>
  const head = versionOf(r) ?? { version: 0, title: '', savedAt: 0 }
  const versions = (Array.isArray(r.versions) ? r.versions : []).flatMap((v) => versionOf(v) ?? [])
  return { ...head, text: typeof r.text === 'string' ? r.text : '', versions: versions.length ? versions : [head] }
}

/** `readPlan`'s refusal before the first save: shown as an empty state, not an error. */
export const isNoPlanYet = (error: string) => error.toLowerCase().includes('no plan saved yet')
