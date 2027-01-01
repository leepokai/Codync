// The event box (host/src/chat/work/): what a bot works on away from its chat is a task in its box, and a bounded
// number of its threads take tasks from it. The chat shows one capsule above the composer; the bot's Details lists
// the tasks. A thread is where a task is worked, with its own session (`threads.ts` reads its transcript).

import { modeWaitsOf, type ModeWaits } from './agent-mode.ts'
import { compactCount } from './compact-count.ts'
import { parseDot, type Dot } from './dot.ts'
import { fill } from './fill.ts'
import { normalizePullRequest, type PullRequest } from './pull-request.ts'
import { clockTime } from './clock-time.ts'
import type { FallbackState } from './fallbacks.ts'
import { botStatus, isShown, usedText, windowTitle, type Bot, type CompactionThreshold, type Entry, type FallbackReason } from './models.ts'
import { isTold } from './threads.ts'
import { isOpenPlan, isPlan, PLAN_OPEN_LINE, planFieldsOf, type PlanFields } from './plans.ts'

/** The six words for work, the same on the wire and in every client. */
export type WorkStatus = 'waiting' | 'working' | 'needsYou' | 'done' | 'failed' | 'stopped'

const STATUSES: readonly string[] = ['waiting', 'working', 'needsYou', 'done', 'failed', 'stopped'] satisfies WorkStatus[]
const WAITS: readonly string[] = ['next', 'behind', 'after', 'usage', 'limitReset'] satisfies WorkWait['kind'][]

/** The most threads a bot may run at once (`hello.maxThreadsLimit`). */
export const MAX_THREADS = 99
/** What a host without `hello.maxThreadsLimit` takes at most. */
export const OLD_MAX_THREADS = 6
/** How many a bot runs at once unless the user changed it: what a client counts with when the host names none. */
export const DEFAULT_THREADS = 3
/** A bot's `maxThreads`: 1 to 99, `unlimited` (`null` from a host with `hello.unlimitedThreads`), or null from a host
 * before the box. */
export type MaxThreads = number | 'unlimited' | null
/** What switching Threads at once to a specific number starts at. */
export const SEEDED_THREADS = 3

/** Why a task waits: a thread to come free, tasks ahead of it, the task it follows, the agent's usage limit, or (every
 *  agent of its chain resting) a limit to reset, when its messages go out again. */
export interface WorkWait {
  kind: 'next' | 'behind' | 'after' | 'usage' | 'limitReset'
  /** `behind`: how many are ahead. */
  ahead: number
  /** `usage`: the agent near its limit; absent from a host before it named one. */
  agent?: string
  /** `limitReset`: when the limit resets and its messages go out again. */
  at?: number
}

/** The fallback step a thread runs on, while it runs on one: the step's agent, login and model, the login heading its
 *  chain, that one's rest, and whether it is back (the thread's next message goes back to it). */
export interface WorkFallback {
  step: number
  agent: string
  loginProfile: string | null
  model: string | null
  /** The head's model: an older host leaves it out. */
  head: { agent: string; loginProfile: string | null; model?: string | null }
  headRest: { until: number; reason: FallbackReason } | null
  headBack: boolean
}

/** Where a task came from when the bot didn't add it itself: a run of the routine `id`, or a request from the bot
 * `id` (null when the asking bot isn't one of this computer's). */
export interface WorkSource {
  kind: 'routine' | 'request'
  id: string | null
}

/** One piece of work in a bot's box (`bot.work`); a plan thread's, or one started from a plan, says so (`PlanFields`). */
export interface WorkTask extends PlanFields {
  id: string
  title: string
  status: WorkStatus
  /** What its thread is doing now; empty until it says. */
  activity: string
  /** The thread that has or had it; null for one no thread has taken. */
  thread: string | null
  wait: WorkWait | null
  /** It gave way to another task once, and starts again from its brief. */
  cutIn: boolean
  createdAt: number
  startedAt: number | null
  /** Since when it does what `activity` says (its turn's start, or its background work's), the working line's clock:
   * not `startedAt`, which counts the task's whole time (#1592). Absent while nothing runs, and from an older host. */
  activeSince?: number
  endedAt: number | null
  /** What its thread reported, or why it failed. */
  result: string
  /** Null for one the bot added. */
  source: WorkSource | null
  /** The git worktree its thread works in, while there is one: its branch and folder. */
  worktree: { branch: string; path: string } | null
  /** The folder its thread works in (the worktree's, for one in a worktree); null until a thread took it. */
  folder: string | null
  /** `folder` is the one Codync made for a thread without a bot, shown as "Own folder"; false from an older host. */
  ownFolder: boolean
  /** A folder on another computer its thread works in (the thread itself runs here); absent for one here, and from an
   *  older host. */
  remote?: RemoteFolder | null
  /** Its thread takes the user's messages, as the host says: the bot's own task whose thread still exists. */
  talk: boolean
  /** The agent a thread the user started runs on, where it isn't its bot's (always without a bot). */
  agent: string | null
  /** Its thread takes files with the user's messages too; false from a host before them, where its box has no +. */
  talkFiles: boolean
  /** It takes one of the bot's seats, as the host says (a thread the user started takes none); null from an older
   * host, where every live task takes one. */
  seat: boolean | null
  /** The agent its thread runs on now, or ran on last (a backend id); null before a thread took it, and from an older host. */
  runsOn: string | null
  /** The outside app that started it over MCP (the name the user gave it); null for any other, and from an older host. */
  startedBy?: string | null
  /** The group chat it was started from (a member bot's `add_task` while answering there); absent for any other, and
   * from an older host. */
  group?: { id: string; name: string }
  /** What its thread's agent runs in the background (a command, a workflow, a monitor), oldest first: the task waits
   * on it. Empty from an older host, and for an agent that doesn't say. */
  background: BackgroundTask[]
  /** The pull request its thread is tied to, as its host last looked it up; null for none, and from an older host. */
  pr: PullRequest | null
  /** The model its thread runs on with that model's settings (for a waiting task, the one it will start on), which
   * `setThreadModel` switches; undefined from a host before it (`hello.threadModel`). */
  model?: ThreadModel
  /** Its agent's login profile; undefined for the default login, and from an older host. */
  loginProfile?: string
  /** It runs on an agent, login or model the user picked for it, not its bot's: it may follow the bot again. */
  pinned?: boolean
  /** How its thread is approved: the mode it works in on the agent it runs on (its bot's threads', or that agent's
   * stand-in for it; null: the agent's default), which its model panel changes (`setThreadOptions`); `own` when it keeps
   * any of its mode, Fast mode and compaction of its own rather than following its bot's threads; `waits` while its
   * running turn works in `mode` and another one, picked since, waits for the next. Undefined from an older host. */
  permissions?: { mode: string | null; own: boolean; waits?: ModeWaits }
  /** Its thread's Fast mode and compaction as it works now, the rest of its model panel's footer; undefined from a host
   * before `hello.threadOptions`. */
  fastMode?: boolean
  compaction?: CompactionThreshold
  /** The fallback step its thread runs on (`runsOn`, `model` and `loginProfile` are that step's); absent on its own. */
  fallback?: WorkFallback
  /** How full its thread's conversation is, as its agent last said; undefined until it says (and for an agent that never
   * does), and from an older host. */
  context?: WorkContext
  /** How much of its plan the account its thread runs on has used: its header's ring. Undefined without a reading of
   * that plan, and from an older host. */
  plan?: PlanRing
  /** How often something was said about it since it was handed out: its words (`taskWords`) are read again as it grows. */
  later: number
  /** Who started it: the user (a thread without a bot, or one started with a bot), or a bot (its `add_task`, a
   * routine's run, another bot's request). Only the user's notify. `bot` from a host before dots. */
  origin: 'user' | 'bot'
  /** The notification dot of a thread the user started (`dot.ts`); null for none and for every thread a bot started. */
  dot: Dot | null
  /** What its thread does while the task works, as its host decides; absent otherwise, and from an older host. */
  phase?: ThreadPhase
  /** Whom its thread waits on while `phase` is `awaiting`. */
  awaiting?: ThreadAwaiting
  /** The card in its bot's chat it waits on, as its host says; absent when none does, and from an older host. */
  card?: TaskCard
}

/** A card a task waits on, and what it asks: one of an agent to sign in to, an approval's tool sentence (translated
 * here) or the card's own words. */
export interface TaskCard {
  id: string
  agent?: string
  tool?: string
  title?: string
}

/** What a working task's thread does (docs/features/work.md#phases-and-whose-move-it-is): a turn runs, work its turn left
 * runs in the background (never taken for stuck), it waits on someone, or the host asked it for its report. */
export type ThreadPhase = 'turn' | 'background' | 'awaiting' | 'settling'
/** Whom a thread in the `awaiting` phase waits on. */
export type ThreadAwaiting = 'user' | 'chat' | 'thread' | 'bot' | 'resend'
const PHASES: readonly string[] = ['turn', 'background', 'awaiting', 'settling'] satisfies ThreadPhase[]
const AWAITING: readonly string[] = ['user', 'chat', 'thread', 'bot', 'resend'] satisfies ThreadAwaiting[]

/** How full a thread's conversation is (ACP `usage_update`): tokens in its context and its window's size. */
export interface WorkContext {
  used: number
  size: number
}

/** How much of its plan the account a thread runs on has used, in the window its header ring shows (`work[].plan`, iOS
 * and Android `PlanRing`). The host picks the window (`usage::ring`): the week, unless another window that holds the
 * thread back is past the host's fixed 75% (`usage::ring`'s `NEAR_PERCENT`) and fuller, which is what stops the thread first. */
export interface PlanRing {
  /** The window's id (`seven_day`, `five_hour`…) and its name as the Usage page shows it ("Weekly"). */
  id: string
  label: string
  /** Whole percent used, 0 to 100. */
  percent: number
  /** Ink while there is room, amber past the guard's headroom, coral used up. */
  level: 'low' | 'near' | 'exhausted'
  resetsAt?: number
  /** The agent's checks fail since this reading: the Usage page's "Out of date". */
  outOfDate: boolean
}

/** The ring's level for a window this full (iOS `PlanRing.Level(percent:)`): amber past the host's fixed 75%
 * (`HEADROOM_PERCENT`), coral used up. */
export const planLevel = (percent: number): PlanRing['level'] => (percent >= 100 ? 'exhausted' : percent > 75 ? 'near' : 'low')

/** `Weekly · 42% used`, the window named as the Usage page names it (`Session` for the 5-hour one). */
export function planLine(plan: PlanRing, tr: Translate): string {
  return `${tr(windowTitle(plan))} · ${usedText(plan.percent, tr)}`
}

/** A work row's `plan`, spread into the task: left out when it doesn't read (a level a newer host adds). */
function planOf(raw: unknown): { plan?: PlanRing } {
  if (!raw || typeof raw !== 'object') return {}
  const { id, label, percent, level, resetsAt, outOfDate } = raw as Record<string, unknown>
  if (typeof id !== 'string' || typeof label !== 'string' || typeof percent !== 'number') return {}
  if (level !== 'low' && level !== 'near' && level !== 'exhausted') return {}
  const plan: PlanRing = { id, label, percent: Math.min(100, Math.max(0, Math.floor(percent))), level, outOfDate: outOfDate === true }
  return { plan: typeof resetsAt === 'number' ? { ...plan, resetsAt } : plan }
}

/** The share of the window in use, 0 to 100. */
export function contextPercent(context: WorkContext): number {
  return Math.min(100, Math.max(0, Math.floor((context.used * 100) / Math.max(context.size, 1))))
}

/** `88% full · 176k of 200k tokens`. */
export function contextLine(context: WorkContext, tr: Translate): string {
  const full = tr('{percent}% full').replace('{percent}', String(contextPercent(context)))
  const tokens = tr('{used} of {size} tokens').replace('{used}', compactCount(context.used)).replace('{size}', compactCount(context.size))
  return `${full} · ${tokens}`
}

/** A work row's `fallback`, spread into the task: left out when it doesn't read. */
function fallbackOf(raw: unknown): { fallback?: WorkFallback } {
  if (!raw || typeof raw !== 'object') return {}
  const f = raw as Record<string, unknown>
  const head = f.head as { agent?: unknown; loginProfile?: unknown; model?: unknown } | null | undefined
  if (typeof f.agent !== 'string' || typeof head?.agent !== 'string') return {}
  const rest = f.headRest as { until?: unknown; reason?: unknown } | null | undefined
  const text = (v: unknown) => (typeof v === 'string' && v ? v : null)
  return {
    fallback: {
      step: typeof f.step === 'number' ? f.step : 1,
      agent: f.agent,
      loginProfile: text(f.loginProfile),
      model: text(f.model),
      head: { agent: head.agent, loginProfile: text(head.loginProfile), model: text(head.model) },
      headRest: typeof rest?.until === 'number' ? { until: rest.until, reason: typeof rest.reason === 'string' ? rest.reason : '' } : null,
      headBack: f.headBack === true,
    },
  }
}

/** A thread on a fallback, as a `FallbackState`; null on its own. */
export function threadFallback(task: WorkTask): FallbackState | null {
  const f = task.fallback
  return f ? { step: { backend: f.agent, loginProfile: f.loginProfile, model: f.model }, head: { backend: f.head.agent, loginProfile: f.head.loginProfile, model: f.head.model }, headRest: f.headRest, headBack: f.headBack } : null
}

/** A work row's `context`, spread into the task: left out when it doesn't read or has no window. */
function contextOf(raw: unknown): { context?: WorkContext } {
  if (!raw || typeof raw !== 'object') return {}
  const { used, size } = raw as { used?: unknown; size?: unknown }
  return typeof used === 'number' && typeof size === 'number' && size > 0 ? { context: { used, size } } : {}
}

/** The user may rename it (`renameWork`): any thread but another bot's request, whose owner named it. A routine's run
 * only where the host's routine runs take messages (`hello.routineRunsTalk`): an older host refuses to rename one. */
export function canRename(task: Pick<WorkTask, 'source'>, routineRunsTalk: boolean): boolean {
  switch (task.source?.kind) {
    case 'routine':
      return routineRunsTalk
    case 'request':
      return false
    default:
      return true
  }
}

/** It waits on a card in its bot's chat: it needs the user, but not only for a usage limit to reset, which has no card. */
export function asksInChat(task: WorkTask): boolean {
  return task.status === 'needsYou' && task.wait?.kind !== 'limitReset'
}

/** A model with that model's settings, as a thread runs on it; `id` null for the agent's default. */
export interface ThreadModel {
  id: string | null
  options: Record<string, string>
}

export const sameModel = (a: ThreadModel, b: ThreadModel) =>
  a.id === b.id && [...new Set([...Object.keys(a.options), ...Object.keys(b.options)])].every((o) => a.options[o] === b.options[o])

/** What a thread's model panel changes in its footer (`setThreadOptions`): one of them, or `follow` to drop what it keeps
 *  of its own. */
export type ThreadOptions = { mode: string } | { fastMode: boolean } | { compaction: CompactionThreshold } | { follow: true }

/** A piece of work a thread's agent reports running in the background. */
export interface BackgroundTask {
  id: string
  /** What the agent calls it: a workflow's name, a command's description. */
  name: string
  /** What it does now, when the agent says (a workflow's phase and agent). */
  activity: string | null
  startedAt: number
}

/** "Started by <app> (MCP)" for a thread an outside app started, else null. */
export const startedByLine = (task: WorkTask, tr: Translate): string | null =>
  task.startedBy ? tr('Started by {name} (MCP)').replace('{name}', task.startedBy) : null

/** "From group <name>" (or "From conversation <name>") for a task a bot started while answering there, else null. */
export const groupLine = (task: WorkTask, tr: Translate, conversation = false): string | null =>
  task.group ? fill(tr(conversation ? 'From conversation {name}' : 'From group {name}'), { name: task.group.name }) : null

/** The agent a task's thread runs on, or will: its own, else the one it was started on, else its bot's (none for the
 * box of threads without a bot). */
export const agentOf = (task: WorkTask, bot: { backend: string; plain?: boolean }) =>
  task.runsOn ?? task.agent ?? (bot.plain ? null : bot.backend)

export type ThreadPlace = 'here' | 'worktree'

/** What a thread the user starts changes from its bot's setup, for its own task (`startThread`'s `setup`): the folder
 * it works in, its model with that model's settings, and how it is approved. What it leaves out is the bot's. */
/** A thread's folder on another computer (`startThread`'s `setup.remote`, a task's `remote`): `computer:path` to the
 *  agent; `made` once that computer made the worktree it asked for (`place: worktree`). */
export interface RemoteFolder {
  computer: string
  path: string
  worktree?: boolean
  made?: { path: string; cwd: string; branch: string }
}

/** Where a remote folder's thread works there, as everything names it: `vps:/srv/app`. */
export const remoteNamed = (remote: RemoteFolder) => `${remote.computer}:${remote.made?.cwd || remote.path}`

/** A task's `remote`, read defensively: none without a computer and a path. */
export function parseRemoteFolder(raw: unknown): RemoteFolder | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  if (typeof r.computer !== 'string' || !r.computer || typeof r.path !== 'string' || !r.path) return null
  const made = r.made && typeof r.made === 'object' ? r.made as Record<string, unknown> : null
  return {
    computer: r.computer,
    path: r.path,
    ...(r.worktree === true ? { worktree: true } : {}),
    ...(made && typeof made.cwd === 'string' ? { made: { path: String(made.path ?? ''), cwd: made.cwd, branch: String(made.branch ?? '') } } : {}),
  }
}

export interface ThreadSetup {
  /** The agent: a thread without a bot names it. */
  backend?: string
  /** The agent's login profile, `''` its default login; left out, the bot's. */
  loginProfile?: string
  cwd?: string
  /** In a git project: its own worktree or the project itself; left out, the bot's worktree mode decides. */
  place?: ThreadPlace
  model?: ThreadModel
  approval?: { mode: string | null }
  /** A thread opened beside a workflow to build it by talking: its workflow tools reach that one only. */
  workflow?: string
  /** A folder on another computer it works in, in place of `cwd` (the thread still runs here, in the bot's folder). */
  remote?: { computer: string; path: string }
}

/** A new thread without a bot once its last choice (`lastPlainThread`) is in: that choice, unless the user picked an
 *  agent, login, model or approvals already (a pick of one never mixes with another agent's others). */
export function withLastChoice(picked: ThreadSetup, last: ThreadSetup): ThreadSetup {
  const untouched = picked.backend === undefined && picked.loginProfile === undefined && picked.model === undefined && picked.approval === undefined
  return untouched ? { ...last, ...picked } : picked
}

type Translate = (text: string) => string
type Raw = Partial<Omit<WorkTask, 'wait' | 'source' | 'worktree' | 'remote' | 'startedBy' | 'group' | 'background' | 'model' | 'pr' | 'context' | 'plan' | 'fallback' | 'phase' | 'awaiting' | 'permissions' | 'fastMode' | 'compaction' | 'card' | keyof PlanFields>> & { startedBy?: { label?: string } | null } & { group?: unknown; background?: unknown; model?: unknown; pr?: unknown; context?: unknown; plan?: unknown; fallback?: unknown; phase?: unknown; awaiting?: unknown; permissions?: unknown; fastMode?: unknown; compaction?: unknown; card?: unknown } & { worktree?: { branch?: string; path?: string } | null } & { remote?: unknown } & { wait?: Partial<WorkWait> | null; source?: { kind?: string; id?: string | null } | null }

/** `bot.work`; a host from before the box sends none, and the feature doesn't show. A task in a status this app
 * doesn't know is left out. */
export function normalizeWork(raw: unknown): WorkTask[] {
  if (!Array.isArray(raw)) return []
  return (raw as (Raw | null)[]).flatMap((t) =>
    t && typeof t.id === 'string' && STATUSES.includes(t.status ?? '')
      ? [{
          id: t.id,
          title: t.title ?? '',
          status: t.status as WorkStatus,
          activity: t.activity ?? '',
          thread: t.thread ?? null,
          wait: t.wait && WAITS.includes(t.wait.kind ?? '') ? { kind: t.wait.kind as WorkWait['kind'], ahead: t.wait.ahead ?? 1, ...(t.wait.agent ? { agent: t.wait.agent } : {}), ...(typeof t.wait.at === 'number' ? { at: t.wait.at } : {}) } : null,
          cutIn: t.cutIn ?? false,
          createdAt: t.createdAt ?? 0,
          startedAt: t.startedAt ?? null,
          ...(typeof t.activeSince === 'number' ? { activeSince: t.activeSince } : {}),
          endedAt: t.endedAt ?? null,
          result: t.result ?? '',
          // A source this app doesn't know reads as the bot's own.
          worktree: t.worktree?.branch ? { branch: t.worktree.branch, path: t.worktree.path ?? '' } : null,
          source: t.source?.kind === 'routine' || t.source?.kind === 'request' ? { kind: t.source.kind, id: t.source.id ?? null } : null,
          folder: t.folder || null,
          ownFolder: t.ownFolder === true,
          remote: parseRemoteFolder(t.remote),
          talk: t.talk ?? false,
          agent: typeof t.agent === 'string' ? t.agent : null,
          talkFiles: t.talkFiles ?? false,
          seat: typeof t.seat === 'boolean' ? t.seat : null,
          runsOn: typeof t.runsOn === 'string' && t.runsOn ? t.runsOn : null,
          ...(typeof t.startedBy?.label === 'string' && t.startedBy.label ? { startedBy: t.startedBy.label } : {}),
          ...groupOf(t.group),
          background: normalizeBackground(t.background),
          pr: normalizePullRequest(t.pr),
          // Both left out when the host doesn't send them, as from a host before `hello.threadModel`.
          ...(t.model && typeof t.model === 'object' ? { model: normalizeModel(t.model) } : {}),
          ...(typeof t.loginProfile === 'string' && t.loginProfile ? { loginProfile: t.loginProfile } : {}),
          ...contextOf(t.context),
          ...planOf(t.plan),
          ...(t.pinned === true ? { pinned: true } : {}),
          ...permissionsOf(t.permissions),
          ...(typeof t.fastMode === 'boolean' ? { fastMode: t.fastMode } : {}),
          ...(isCompaction(t.compaction) ? { compaction: t.compaction } : {}),
          ...fallbackOf(t.fallback),
          ...planFieldsOf(t as Record<string, unknown>),
          later: typeof t.later === 'number' ? t.later : 0,
          origin: t.origin === 'user' ? 'user' : 'bot',
          dot: t.origin === 'user' ? parseDot(t.dot) : null,
          // One this app doesn't know (a newer host's) is left out: the row says what it did before.
          ...(typeof t.phase === 'string' && PHASES.includes(t.phase) ? { phase: t.phase as ThreadPhase } : {}),
          ...(typeof t.awaiting === 'string' && AWAITING.includes(t.awaiting) ? { awaiting: t.awaiting as ThreadAwaiting } : {}),
          ...cardOf(t.card),
        }]
      : [],
  )
}

/** A task's `card`, left out when absent or malformed. */
function cardOf(raw: unknown): Pick<WorkTask, 'card'> {
  if (!raw || typeof raw !== 'object') return {}
  const { id, agent, tool, title } = raw as Record<string, unknown>
  if (typeof id !== 'string' || !id) return {}
  return { card: { id, ...(typeof agent === 'string' ? { agent } : {}), ...(typeof tool === 'string' ? { tool } : {}), ...(typeof title === 'string' ? { title } : {}) } }
}

/** A task's `permissions`, left out when absent or malformed (an older host). */
function permissionsOf(raw: unknown): Pick<WorkTask, 'permissions'> {
  if (!raw || typeof raw !== 'object') return {}
  const { mode, own, waits } = raw as { mode?: unknown; own?: unknown; waits?: unknown }
  const waiting = modeWaitsOf(waits)
  return { permissions: { mode: typeof mode === 'string' && mode ? mode : null, own: own === true, ...(waiting ? { waits: waiting } : {}) } }
}

/** A compaction threshold as the host sends it: a named one, or a size in tokens. */
const isCompaction = (raw: unknown): raw is CompactionThreshold =>
  raw === 'early' || raw === 'nearLimit' || raw === 'off' || (typeof raw === 'number' && raw > 0)

/** A task's `group`, left out when absent or malformed. */
function groupOf(raw: unknown): Pick<WorkTask, 'group'> {
  if (!raw || typeof raw !== 'object') return {}
  const { id, name } = raw as { id?: unknown; name?: unknown }
  return typeof id === 'string' && id && typeof name === 'string' ? { group: { id, name } } : {}
}

/** A bot's group chat at work (`bot.groupChats`): it answers in `group`, takes no seat and has no task. */
export interface GroupChat {
  group: string
  status: 'working' | 'needsYou'
  activity: string
  startedAt: number | null
}

/** A bot's `groupChats` as the host sends them; a row this app can't read (a newer status) is left out. */
export function normalizeGroupChats(raw: unknown): GroupChat[] {
  if (!Array.isArray(raw)) return []
  return (raw as (Partial<GroupChat> | null)[]).flatMap((r) =>
    r && typeof r.group === 'string' && (r.status === 'working' || r.status === 'needsYou')
      ? [{ group: r.group, status: r.status, activity: r.activity ?? '', startedAt: typeof r.startedAt === 'number' ? r.startedAt : null }]
      : [],
  )
}

/** A work row's `model`, a setting that isn't text left out. */
function normalizeModel(raw: object): ThreadModel {
  const { id, options } = raw as { id?: unknown; options?: unknown }
  const entries = options && typeof options === 'object' ? Object.entries(options).filter((e): e is [string, string] => typeof e[1] === 'string') : []
  return { id: typeof id === 'string' && id ? id : null, options: Object.fromEntries(entries) }
}

function normalizeBackground(raw: unknown): BackgroundTask[] {
  if (!Array.isArray(raw)) return []
  return (raw as (Partial<BackgroundTask> | null)[]).flatMap((t) =>
    t && typeof t.id === 'string'
      ? [{
          id: t.id,
          name: t.name ?? '',
          activity: t.activity || null,
          startedAt: t.startedAt ?? 0,
        }]
      : [],
  )
}

/** The capsule over a thread's message box while its agent runs work in the background: what the one piece does, or
 * the names of several, since the oldest began. Null while nothing runs there. */
export function backgroundLabel(task: WorkTask, tr: Translate): { text: string; since: number } | null {
  const [first] = task.background
  if (!first) return null
  const text = task.background.length === 1
    ? [tr(first.name), first.activity].filter(Boolean).join(' · ')
    : task.background.map((t) => tr(t.name)).join(', ')
  return { text, since: first.startedAt }
}

/** `bot.maxThreads`, within 1 to 99, or `unlimited` for `null`; null from a host before the box (no field). */
export const normalizeMaxThreads = (raw: unknown): MaxThreads =>
  raw === null ? 'unlimited' : typeof raw === 'number' ? Math.min(MAX_THREADS, Math.max(1, Math.round(raw))) : null

/** `maxThreads` as the host sends it, which `normalizeMaxThreads` reads back: null for `unlimited`, no field for none. */
export const wireMaxThreads = (maxThreads: MaxThreads) => (maxThreads === 'unlimited' ? null : (maxThreads ?? undefined))

/** A thread has it: working, or waiting on the user's approval. */
export const isLive = (task: WorkTask) => task.status === 'working' || task.status === 'needsYou'

/** How the Threads page groups what doesn't need the user: under the folder (or routine) it works for, under its
 * bot, under its computer, by status (`threadStatusGroup`), or not at all. One at a time. */
export type ThreadGrouping = 'folder' | 'bot' | 'computer' | 'status' | 'none'

/** Group by status's groups below Needs you, in the order they show: something unseen (a failed turn too), working,
 * waiting for a seat, then the rest (`bot` lists: idle; `thread` lists: done). Needs you is the list's own top section. */
export type StatusGroup = 'unread' | 'working' | 'waiting' | 'rest'
export const STATUS_GROUPS: readonly StatusGroup[] = ['unread', 'working', 'waiting', 'rest']

/** Group by status's groups of bots, in the order they show: a bot waits for no seat, and needs you is a group. */
export type BotStatusGroup = 'needsYou' | Exclude<StatusGroup, 'waiting'>
export const BOT_STATUS_GROUPS: readonly BotStatusGroup[] = ['needsYou', 'unread', 'working', 'rest']

/** A Group by status heading's phrase: the rest are idle bots, or done threads. */
export function statusGroupTitle(group: 'needsYou' | StatusGroup, list: 'bots' | 'threads'): string {
  switch (group) {
    case 'needsYou': return 'Needs you'
    case 'unread': return 'Unread'
    case 'working': return 'Working'
    case 'waiting': return 'Waiting'
    case 'rest': return list === 'bots' ? 'Idle' : 'Done'
  }
}

/** A bot's place in Group by status: it or one of its threads needs the user, its chat has something unread, it works
 * (its chat or its box), else idle. The first that holds. */
export function botStatusGroup(bot: { status: string; outside: OutsideStatus | null; dot: Dot | null; work: WorkTask[] }): BotStatusGroup {
  const status = outsideStatus(bot)
  if (status === 'needsYou' || bot.dot === 'needsYou' || bot.work.some((t) => t.status === 'needsYou')) return 'needsYou'
  if (bot.dot === 'unread' || bot.dot === 'failed') return 'unread'
  return status === 'working' || bot.work.some(isLive) ? 'working' : 'rest'
}

/** A thread's place in Group by status (below Needs you): a status that doesn't show (`shown`) counts as done. */
export function threadStatusGroup({ task, shown }: { task: WorkTask; shown: boolean }): StatusGroup {
  if (task.dot === 'unread' || task.dot === 'failed') return 'unread'
  // An open plan waits for the user to start it: never done.
  if (isOpenPlan(task)) return 'waiting'
  return !shown ? 'rest' : task.status === 'working' ? 'working' : task.status === 'waiting' ? 'waiting' : 'rest'
}
/** When a thread last moved: it ended, else it started, else it was added. */
const lastActive = (t: WorkTask) => t.endedAt ?? t.startedAt ?? t.createdAt

/** It takes one of the bot's seats (`maxThreads`): the host's word, else a live task. */
export const takesSeat = (task: WorkTask) => task.seat ?? isLive(task)

/** Still in the box's hands: a thread has it, or it waits for one. */
export const isOpen = (task: WorkTask) => isLive(task) || task.status === 'waiting'

export interface ThreadRowOf<T> {
  of: T
  task: WorkTask
  /** Whether its status shows (`threadMark`): a thread the user started, or one a bot started while its computer has
   * *Show bot threads' status* on. */
  shown: boolean
}

/** The one Threads group of every thread that works in a folder Codync made for it (`ownFolder`): titled "Own folder",
 * a phrase the view looks up. */
export const OWN_FOLDER_GROUP = 'folder:own'

/** The one Threads group, by bot, of every computer's threads without a bot (`plain`): titled "No bot", a phrase the
 * view looks up. */
export const NO_BOT_GROUP = 'bot:plain'

/** One group of the Threads page: a folder a thread works in outside its bot's own, a routine's runs, a bot, or a
 * computer. */
export interface ThreadGroup<T> {
  key: string
  kind: 'folder' | 'routine' | 'bot' | 'computer'
  /** The folder's last name, the routine's, the bot's or the computer's. */
  title: string
  rows: ThreadRowOf<T>[]
}

/**
 * All bots' work as the Threads page lists it, newest first (or as `sort` says, inside each group): what needs the user on top, then the groups `grouping`
 * makes (a folder a thread works in outside its bot's own, a worktree of it being the bot's; a routine's runs; or a
 * group per bot, in `roster`'s order, which is the bot list's; or a group per computer, `computerOf` naming it, in
 * the order the computers come), then the rest. A plan thread is listed where its group puts it; inside a group its
 * plans come first, above its other threads (`groupParts`). `keyOf` tells the bots apart.
 */
export function threadSections<T extends { bot: { work: WorkTask[]; name: string; cwd?: string; plain?: boolean } }>(roster: T[], grouping: ThreadGrouping, keyOf: (of: T) => string, computerOf: (of: T) => string = () => '', byActivity = false, botStatus: (of: T) => boolean = () => false): {
  needsYou: ThreadRowOf<T>[]
  groups: ThreadGroup<T>[]
  /** Grouped by status: each status group below Needs you with rows, in `STATUS_GROUPS`' order. */
  byStatus: { group: StatusGroup; rows: ThreadRowOf<T>[] }[]
  recent: ThreadRowOf<T>[]
} {
  // Every computer's box of threads without a bot shares one group.
  const botKey = (of: T) => (of.bot.plain ? NO_BOT_GROUP : `bot:${keyOf(of)}`)
  const time = byActivity ? lastActive : (t: WorkTask) => t.createdAt
  const newest = (a: ThreadRowOf<T>, b: ThreadRowOf<T>) => time(b.task) - time(a.task)
  const rows = roster.flatMap((of) => of.bot.work.map((task) => ({ of, task, shown: task.origin === 'user' || botStatus(of) })))
  // A bot-started thread whose status doesn't show isn't under Needs you: its bot's chat carries its card.
  const asks = (r: ThreadRowOf<T>) => r.task.status === 'needsYou' && r.shown
  const needsYou = rows.filter(asks).sort(newest)
  const rest = rows.filter((r) => !asks(r)).sort(newest)
  const groups = new Map<string, ThreadGroup<T>>()
  const recent: ThreadRowOf<T>[] = []
  const byStatus = STATUS_GROUPS.map((group) => ({ group, rows: grouping === 'status' ? rest.filter((r) => threadStatusGroup(r) === group) : [] }))
    .filter((each) => each.rows.length)
  for (const row of grouping === 'status' ? [] : rest) {
    const { of, task } = row
    const path = wherePath(task)
    const group: Omit<ThreadGroup<T>, 'rows'> | null =
      grouping === 'bot' ? { key: botKey(of), kind: 'bot', title: of.bot.plain ? 'No bot' : of.bot.name }
      : grouping === 'computer' ? { key: `computer:${computerOf(of)}`, kind: 'computer', title: computerOf(of) }
      : grouping === 'none' ? null
      : task.source?.kind === 'routine' ? { key: `routine:${keyOf(of)}:${task.source.id ?? task.title}`, kind: 'routine', title: task.title }
      : task.ownFolder ? { key: OWN_FOLDER_GROUP, kind: 'folder', title: 'Own folder' }
      : path && !task.worktree && path !== of.bot.cwd ? { key: `folder:${path}`, kind: 'folder', title: path.split(/[\\/]/).filter(Boolean).pop() ?? path }
      : null
    if (!group) recent.push(row)
    else (groups.get(group.key) ?? groups.set(group.key, { ...group, rows: [] }).get(group.key)!).rows.push(row)
  }
  // A bot's group keeps the bot list's order, a computer's the computers'; the others come newest first, as their rows do.
  const ordered = grouping === 'bot' ? roster.map(botKey) : grouping === 'computer' ? roster.map((of) => `computer:${computerOf(of)}`) : null
  const byBot = (ordered ? [...new Set(ordered)].flatMap((key) => groups.get(key) ?? []) : [...groups.values()])
    .map((g) => {
      const { threads, plans } = groupParts(g.rows)
      return { ...g, rows: [...plans, ...threads] }
    })
  return { needsYou, groups: byBot, byStatus, recent }
}

/** The key a group's Plans heading folds under, in the same set as the group's own. */
export const plansFoldKey = (group: { key: string }): string => `plans/${group.key}`

/** A Threads group's two parts: its plan threads, which it lists first under a small Plans heading, and its threads. */
export function groupParts<R extends { task: WorkTask }>(rows: R[]): { threads: R[]; plans: R[] } {
  return { threads: rows.filter((r) => !isPlan(r.task)), plans: rows.filter((r) => isPlan(r.task)) }
}

/** How a bot stands outside its chat, as the host says it (`bot.outside`); null from a host before it. */
export interface OutsideStatus {
  /** idle | working | needsYou | failed, or a newer one. */
  status: string
  startedAt: number | null
}

export const normalizeOutside = (raw: unknown): OutsideStatus | null => {
  const outside = raw as Partial<OutsideStatus> | null | undefined
  return outside && typeof outside.status === 'string' ? { status: botStatus(outside.status), startedAt: outside.startedAt ?? null } : null
}

/** The status a bot has for what shows it outside its chat (its avatar, the tray, the notch island): it needs the
 * user while its chat or one of its tasks does, it works while its chat or its box does, else the chat's own status.
 * The host's word (`bot.outside`); the chat's own status from a host before it, as on every client. */
export function outsideStatus(bot: { status: string; outside: OutsideStatus | null }): string {
  return bot.outside?.status ?? bot.status
}

/** Working or waiting on the user, outside its chat: the tray's working mark. */
export function worksOutside(bot: { status: string; outside: OutsideStatus | null }): boolean {
  const status = outsideStatus(bot)
  return status === 'working' || status === 'needsYou'
}

/** The Details timeline's sections of tasks, each in the order its rows show. */
export interface WorkSections {
  /** The threads that run now in the bot's seats: tasks that need the user, then the working ones. */
  threads: WorkTask[]
  /** The threads that run now outside its seats, as the host says (`seat: false`: one the user or an outside app
   * started), in the same order: listed under Threads after those, with the bot's group chats. */
  outside: WorkTask[]
  /** The seats taken (the heading's `2` of `2 / 3`), as the host says: a thread the user started takes none. */
  inUse: number
  /** The most threads allowed (the heading's `3` of `2 / 3`; `2 / 1` right after the ceiling was lowered); null with
   * no ceiling (`2 / ∞`, no Free rows). */
  atOnce: number | null
  /** The threads not in use, a `Free` row each. */
  free: number
  /** The event box, what waits for a thread: waiting tasks in the order they will be taken. */
  box: WorkTask[]
  /** Tasks that ended in the last day, newest first. */
  recent: WorkTask[]
}

export function workSections(work: WorkTask[], maxThreads: MaxThreads): WorkSections {
  const of = (status: WorkStatus) => work.filter((t) => t.status === status)
  const live = [...of('needsYou'), ...of('working')]
  const atOnce = maxThreads === 'unlimited' ? null : (maxThreads ?? DEFAULT_THREADS)
  const inUse = work.filter(takesSeat).length
  return {
    threads: live.filter(takesSeat),
    // Open plans after them: a plan not started yet stays up here, never with the ended ones.
    outside: [...live.filter((t) => !takesSeat(t)), ...work.filter(isOpenPlan)],
    inUse,
    atOnce,
    free: atOnce === null ? 0 : Math.max(0, atOnce - inUse),
    box: of('waiting'),
    recent: work.filter((t) => (t.status === 'done' && !isOpenPlan(t)) || t.status === 'failed' || t.status === 'stopped'),
  }
}

/** Whether the Details show Threads: while the bot has work or a group chat (`inGroup`), and only with a row
 * to show; threads that take no seat alone leave an unlimited bot no free row. */
export function showsThreads({ threads, outside, box, free }: WorkSections, inGroup: boolean): boolean {
  const running = threads.length + outside.length > 0 || inGroup
  return (running || box.length > 0) && (running || free > 0)
}

const counted = (text: string, count: number, tr: Translate) => tr(text).replaceAll('{count}', () => String(count))

/** `2 working · 3 waiting`, a part left out at none; empty with neither. */
export function workCounts(work: WorkTask[], tr: Translate): string {
  const working = work.filter((t) => t.status === 'working').length
  const waiting = work.filter((t) => t.status === 'waiting').length
  return [working ? counted('{count} working', working, tr) : '', waiting ? counted('{count} waiting', waiting, tr) : ''].filter(Boolean).join(' · ')
}

/** What the capsule says after `Work ·`. */
export interface CapsuleLabel {
  /** What leads it: a task waits on the user (the text starts with that), some task works, or all of them wait. */
  mark: 'needsYou' | 'working' | 'waiting'
  text: string
  /** Since when the one working task does what `text` says (`activeSince`, not the task's whole time): the capsule's
   * time. Null when nothing of it runs right now, and when it counts tasks instead. */
  since: number | null
  /** The one task a thread has, which the capsule's Stop stops; null with none or several. */
  stops: WorkTask | null
}

/** The capsule while any task is live or waiting; null otherwise. */
export function capsuleLabel(work: WorkTask[], tr: Translate): CapsuleLabel | null {
  const live = work.filter(isLive)
  const waiting = work.filter((t) => t.status === 'waiting')
  if (live.length + waiting.length === 0) return null
  const stops = live.length === 1 ? live[0]! : null
  if (live.some((t) => t.status === 'needsYou')) {
    return { mark: 'needsYou', text: [tr('Needs you'), workCounts(work, tr)].filter(Boolean).join(' · '), since: null, stops }
  }
  if (stops && waiting.length === 0) {
    const what = phaseWords(stops) ?? stops.activity
    return { mark: 'working', text: what ? tr(what) : stops.title, since: stops.activeSince ?? null, stops }
  }
  return { mark: live.length ? 'working' : 'waiting', text: workCounts(work, tr), since: null, stops }
}

/** A roster row's line while something goes on, the most pressing first: it needs the user, what its chat does, how
 * many tasks work and wait. Null when the row reads as usual (its last message). */
export interface RosterLine {
  kind: 'needsYou' | 'working' | 'work'
  text: string
}

export function rosterLine(bot: { status: string; activity: string; work: WorkTask[] }, tr: Translate): RosterLine | null {
  if (bot.status === 'needsYou') return { kind: 'needsYou', text: tr(bot.activity || 'Needs approval') }
  if (bot.work.some((t) => t.status === 'needsYou')) return { kind: 'needsYou', text: tr('Needs you') }
  if (bot.status === 'working') return { kind: 'working', text: tr(bot.activity || 'Working…') }
  const counts = workCounts(bot.work, tr)
  return counts ? { kind: 'work', text: counts } : null
}

/** A bot's line outside the chat window (the tray menu, the notch island), in the roster row's order: it needs the
 * user, what its chat does, how many tasks work and wait, then its last message. Null with none of them. */
export function summaryLine(bot: { status: string; activity: string; work: WorkTask[] } & LastMessage, tr: Translate): string | null {
  if (bot.status === 'needsYou') return tr('Needs your response')
  return rosterLine(bot, tr)?.text ?? lastLine(bot, tr)
}

type LastMessage = { lastMessage?: string | null; lastMine?: boolean }

/** A bot's newest message as a list shows it: the user's own says so in the app's language. */
export function lastLine({ lastMessage, lastMine }: LastMessage, tr: Translate): string | null {
  if (!lastMine || !lastMessage?.startsWith('You: ')) return lastMessage ?? null
  return fill(tr('You: {text}'), { text: lastMessage.slice('You: '.length) })
}

/** A task's status in a word. */
export function workStatusWord(status: WorkStatus): string {
  switch (status) {
    case 'waiting':
      return 'Waiting'
    case 'working':
      return 'Working'
    case 'needsYou':
      return 'Needs you'
    case 'done':
      return 'Done'
    case 'failed':
      return 'Failed'
    case 'stopped':
      return 'Stopped'
  }
}

/** Why a waiting task waits. */
export function waitText(task: WorkTask, tr: Translate, now = Date.now()): string {
  if (task.cutIn) return tr('Was cut in on; starts again')
  switch (task.wait?.kind) {
    case 'next':
      return tr('Next up')
    case 'behind':
      return counted('{count} ahead', task.wait.ahead, tr)
    case 'after':
      return tr('Follows what it works on')
    case 'usage':
      return task.wait.agent ? fill(tr('Waiting: {agent} usage near limit'), { agent: task.wait.agent }) : tr('Waiting: usage near limit')
    case 'limitReset':
      return task.wait.at ? fill(tr('Waiting: resends at {time}'), { time: clockTime(task.wait.at, now) }) : tr('Waiting for a usage limit to reset')
    default:
      return tr('Waiting')
  }
}

/** What a working task's thread does between turns, as its host's `phase` says: a phrase to translate. Null during a
 * turn (its activity says more), and from an older host. */
export function phaseWords(task: Pick<WorkTask, 'phase' | 'awaiting'>): string | null {
  switch (task.phase) {
    case 'background': return 'In the background'
    case 'awaiting':
      switch (task.awaiting) {
        case 'user': return 'Needs you'
        case 'chat': return "Waiting for the chat's answer"
        case 'thread': return 'Waiting for another thread'
        case 'bot': return 'Waiting for another bot'
        case 'resend': return 'Waiting to resend'
        default: return null
      }
    case 'settling': return 'Writing its report'
    default: return null
  }
}

/** How a task stands, beside its title: why it waits, what its thread does, or how it ended (a failed or stopped one says why). */
/** What a group chat's row says beside its group: it needs the user, else what it does. */
export function groupChatLine(chat: GroupChat, tr: Translate): string {
  if (chat.status === 'needsYou') return tr('Needs you')
  return chat.activity ? tr(chat.activity) : tr('Replying in the group')
}

export function taskLine(task: WorkTask, tr: Translate): string {
  switch (task.status) {
    case 'waiting':
      return waitText(task, tr)
    case 'working':
      return tr(phaseWords(task) ?? (task.activity || 'Working'))
    case 'failed':
    case 'stopped':
      return tr(task.result || workStatusWord(task.status))
    case 'done':
      return tr(isOpenPlan(task) ? PLAN_OPEN_LINE : workStatusWord(task.status))
    default:
      return tr(workStatusWord(task.status))
  }
}

/** Try again is offered on a task that failed or was stopped, unless another bot asked for it: that bot has its
 * answer already. A routine's task runs the routine again. */
export const canRetry = (task: WorkTask) => (task.status === 'failed' || task.status === 'stopped') && task.source?.kind !== 'request'

/** A thread has it and it may give way to a task that cuts in: only work the bot added that holds a seat. A routine's
 * run or another bot's request is stopped, never set aside, and a thread the user started (no seat) never gives way. */
export const givesWay = (task: WorkTask) => isLive(task) && task.source === null && task.seat !== false

/** It waits only because `bot` slows down near its agent's usage limit: the user may start it anyway
 * (`workStartAnyway`), or turn the slowing off in the bot's Settings (`slowNearLimit`). Never from a host without
 * that setting, which has no Start anyway. */
export const waitsForUsage = (bot: Pick<Bot, 'slowNearLimit'>, task: WorkTask) => bot.slowNearLimit !== null && heldForUsage(task)

/** It waits near its agent's usage limit: its row reads the reason whole, on its own line under the title. */
export const heldForUsage = (task: WorkTask) => task.status === 'waiting' && task.wait?.kind === 'usage'

/** Every seat is taken, so the task first in line can only start now if a thread gives way, and one may. Not one that
 * follows unfinished work or waits for usage: a freed thread wouldn't start it. */
export function canCutIn(work: WorkTask[], maxThreads: MaxThreads): boolean {
  const first = work.find((t) => t.status === 'waiting')
  const held = first?.wait?.kind === 'after' || first?.wait?.kind === 'usage'
  const full = maxThreads !== 'unlimited' && work.filter(takesSeat).length >= (maxThreads ?? DEFAULT_THREADS)
  return !!first && !held && work.some(givesWay) && full
}

/** What a task's card asks: which agent to sign in to, an approval's tool sentence or title, a choice's question. */
export function cardAsk(card: TaskCard, tr: Translate): string {
  if (card.agent) return fill(tr('Needs {agent} sign-in'), { agent: card.agent })
  return card.tool ? tr(card.tool) : (card.title ?? '')
}

/** Why a thread that takes no message is read only, as a catalog key: its result has an owner already. Null for an
 * task that takes messages, and for the bot's own (nothing to explain). `routineRunsTalk`: the host's routine runs
 * take messages (`hello.routineRunsTalk`), so one that takes none just has no thread yet. */
export function readOnlyReason(task: Pick<WorkTask, 'talk' | 'source'>, routineRunsTalk: boolean): string | null {
  if (task.talk) return null
  switch (task.source?.kind) {
    // Only a host from before routine runs took messages.
    case 'routine':
      return routineRunsTalk ? null : "Read only: a routine's run"
    case 'request':
      return "Read only: another bot's request"
    default:
      return null
  }
}

/** Where a task's thread works, in one quiet line; `own`'s text is a phrase to look up. */
export interface WhereLine {
  kind: 'folder' | 'branch' | 'own'
  text: string
}

/** The branch when the task has a worktree of its own, else its folder with the home folder as `~` ("Own folder" for
 * the one Codync made for it). Null for a task no thread has taken. */
export function whereLine(task: Pick<WorkTask, 'folder' | 'worktree' | 'ownFolder' | 'remote'>, home: string): WhereLine | null {
  // On another computer: `vps:/srv/app`, never relative to this computer's home.
  if (task.remote) return { kind: 'folder', text: remoteNamed(task.remote) }
  if (task.worktree) return { kind: 'branch', text: task.worktree.branch }
  if (task.folder && task.ownFolder) return { kind: 'own', text: 'Own folder' }
  return task.folder ? { kind: 'folder', text: homeRelative(task.folder, home) } : null
}

/** The full path the where line copies: the thread's folder, or its worktree's from a host that names no folder. */
export const wherePath = (task: Pick<WorkTask, 'folder' | 'worktree' | 'remote'>): string | null =>
  (task.remote ? remoteNamed(task.remote) : null) ?? task.folder ?? (task.worktree?.path || null)

/** `path` with the home folder as `~`, on either kind of separator; unchanged outside the home folder or without one. */
function homeRelative(path: string, home: string): string {
  const root = home.replace(/[\\/]+$/, '')
  if (!root || !path.startsWith(root)) return path
  const rest = path.slice(root.length)
  return rest === '' || /^[\\/]/.test(rest) ? `~${rest}` : path
}

/** What Settings says of the bot's folder: git isn't on the computer, the folder is in a repository, or it isn't. */
export type GitState = 'repo' | 'none' | 'missing'

export function gitState(bot: { gitRepo: boolean; gitInstalled: boolean }): GitState {
  if (!bot.gitInstalled) return 'missing'
  return bot.gitRepo ? 'repo' : 'none'
}

/** A thread's transcript as its panel shows it: what the host told the thread first (`told`, folded at the top), then
 * the rest in order, without what no view lists (`isShown`). What the thread `threadId` put in the bot's `chat` (a
 * file, a voice note, an artifact, a card, answered or not) joins the rest where it came. The card the thread waits on
 * (`waitingCard`, its task's `cardId` first) is the last row: the agent goes on after `request_decision`, and the card
 * the user answers belongs at the bottom, by the message box. */
export function threadEntries(entries: Entry[], chat: Entry[] = [], threadId = '', cardId?: string | null): { told: Entry | null; rest: Entry[] } {
  const shown = entries.filter(isShown)
  // Another thread's message, an outside app's, or the chat's or another bot's answer is never what it was told first, even where
  // the transcript starts with one.
  const told = shown.find((e) => isTold(e) && !e.data.fromThread && !e.data.mcp && !e.data.relay) ?? null
  const own = shown.filter((e) => e !== told)
  const shared = chat.filter((e) => e.data.thread?.id === threadId && isShown(e))
  const waiting = waitingCard(own, shared, cardId)
  const rest = byTime(own, shared)
  return { told, rest: waiting ? [...rest.filter((e) => e !== waiting), waiting] : rest }
}

const isPendingCard = (e: Entry) => e.kind === 'notice' && !!e.data.decision && e.data.status === 'pending' && !e.data.removed

/** The choice card a thread waits on: its task's card (`cardId`) in the bot's `chat`, else the latest of its `own`
 * transcript's (a plan thread's), while it is pending; a card taken back or answered is none. An answered card stays
 * where it came, before what its answer made. */
function waitingCard(own: Entry[], chat: Entry[], cardId?: string | null): Entry | null {
  const task = cardId ? chat.find((e) => e.id === cardId && isPendingCard(e)) : undefined
  return task ?? own.findLast(isPendingCard) ?? null
}

/** `own` and `shared`, each kept in its order, as one list in time order (`createdAt`); at the same moment `own` first. */
function byTime(own: Entry[], shared: Entry[]): Entry[] {
  const out: Entry[] = []
  let next = 0
  for (const e of own) {
    while (next < shared.length && shared[next]!.createdAt < e.createdAt) out.push(shared[next++]!)
    out.push(e)
  }
  return out.concat(shared.slice(next))
}
