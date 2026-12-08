import type { RosterItem } from '../../store/app-model'
import { refKey } from '../../store/bot-ref.ts'
import { trNow } from '../../lib/tr-now.ts'

/** One agent, one model and its options, applied to every bot the user checked. */
export interface ApplyPlan {
  items: RosterItem[]
  backend: string
  model: string | null
  options: Record<string, string>
}

/** The checked bots, in roster order. Bot ids repeat across computers, so keys are `computer/bot`. */
export const filterChecked = (items: RosterItem[], checked: Set<string>) =>
  items.filter((i) => checked.has(refKey(i.ref)))

/** Why a row was not written, as the event counts it: the reason's text stays in the row, never in analytics. */
export type PlanRefusal = 'modelMissing' | 'catalogUnreadable' | 'settingsRejected'

/** One bot's fate: `ok` rows are saved, the rest carry the reason they were skipped and which count they add. */
export type PlanRow =
  | { item: RosterItem; ok: true }
  | { item: RosterItem; ok: false; reason: string; refusal: PlanRefusal }

/** `Not available on {computer}`, with the computer's name filled in. */
export const notAvailable = (computer: string) => trNow('Not available on {computer}').replace('{computer}', () => computer)

/** `Couldn't check {computer}'s models`: the catalog read failed, so the row is not written. */
export const notCheckable = (computer: string) => trNow("Couldn't check {computer}'s models").replace('{computer}', () => computer)

/** `Those settings aren't available on {computer}`: the model is offered, its values are not. */
export const settingsUnavailable = (computer: string) =>
  trNow("Those settings aren't available on {computer}").replace('{computer}', () => computer)

/**
 * Apply must ask a computer whether it offers the pick when a named model is chosen, or when settings travel with the
 * agent's default. An empty default asks nothing: every computer allows it.
 */
export const needsCheck = (plan: ApplyPlan): boolean =>
  (plan.model?.trim() ?? '') !== '' || Object.keys(plan.options).length > 0

/** What `checkModelOptions` answers: the pick is fine on that login, or the host's own kind for refusing it. */
export type CheckAnswer = { ok: true } | { ok: false; refusal: 'modelMissing' | 'settingsRejected' }

/**
 * What a computer's answer was, as a row reads it: fine, refused, a read that failed (`error` also
 * carries the failure, so the row can show its own words — the count stays the read's kind either
 * way), a key every checked bot was hidden from while it was asked (`hidden`: never asked, so a row
 * the filter shows again by the save loop is not reached, not a failed read), or no answer yet.
 */
export type RowCheck =
  | { kind: 'ok' }
  | { kind: 'refused'; refusal: 'modelMissing' | 'settingsRejected' }
  | { kind: 'error'; error: unknown }
  | { kind: 'hidden' }
  | { kind: 'none' }

/**
 * The check an Apply asks each computer and login for: the model and settings the whole plan applies, so the host's
 * own check (`checkModelOptions`) says whether that agent offers them there. The host reads a fresh list for it, and
 * no client keeps a copy of that rule: a client that judged catalogs itself would drift from the host's.
 */
export const checkRequest = (plan: ApplyPlan, loginProfile: string | null) => ({
  backend: plan.backend,
  model: plan.model,
  modelOptions: { ...plan.options },
  ...(loginProfile ? { loginProfile } : {}),
})

/**
 * The login a row keeps when `backend` is applied: its own when the agent stays the same, or the
 * default login when the bot moves to another agent (a profile belongs to one agent only).
 */
export const loginProfileFor = (bot: { backend?: unknown; loginProfile?: string | null }, backend: string): string | null =>
  bot.backend === backend && typeof bot.loginProfile === 'string' && bot.loginProfile !== '' ? bot.loginProfile : null

/** The minimal patch, plus the login snapshot the host must still have when it saves under its write lock. */
export const applyPatch = (item: RosterItem, plan: ApplyPlan): Record<string, unknown> => ({
  id: item.ref.botId,
  backend: plan.backend,
  loginProfile: loginProfileFor(item.bot, plan.backend),
  expectedBackend: item.bot.backend,
  expectedLoginProfile: item.bot.loginProfile ?? null,
  model: plan.model,
  modelOptions: { ...plan.options },
  // Left out, the host keeps the saved launch command. Null clears it, and only a different built-in agent does that.
  ...(plan.backend !== 'custom' && plan.backend !== item.bot.backend ? { command: null } : {}),
})

/**
 * Which bots the plan can save to, decided by the host before anything is written, in roster order.
 *
 * Each bot's own login is asked (`checkModelOptions`): a bot whose agent there doesn't offer the model,
 * or doesn't list those settings for it, is skipped with the reason the host's refusal names; so is one
 * whose answer couldn't be read or hasn't come - an unverified model is not written. A plan with no
 * model and no settings asks nothing (`needsCheck`) and every bot takes it. `checkFor` receives the row,
 * so one computer is asked once per login.
 */
export const planRows = (plan: ApplyPlan, checkFor: (item: RosterItem) => RowCheck): PlanRow[] => {
  if (!needsCheck(plan)) return plan.items.map((item) => ({ item, ok: true }))
  return plan.items.map((item) => {
    const check = checkFor(item)
    if (check.kind === 'ok') return { item, ok: true }
    if (check.kind === 'refused')
      return {
        item,
        ok: false,
        reason:
          check.refusal === 'modelMissing'
            ? notAvailable(item.computer.name)
            : settingsUnavailable(item.computer.name),
        refusal: check.refusal,
      } as const
    return { item, ok: false, reason: notCheckable(item.computer.name), refusal: 'catalogUnreadable' } as const
  })
}

/** Every roster key, for `Select all`. */
export const allKeys = (items: RosterItem[]) => items.map((i) => refKey(i.ref))

/** Why an apply failed, in the five kinds the event counts: a refused row's kind, the host's guard, or the save. */
export type ApplyFailure = PlanRefusal | 'hostGuard' | 'saveError'

/** A run's counts: what it asked for, what landed, what failed, and one count per failure kind. */
export type Tally<K extends string> = { requested: number; applied: number; failed: number } & Record<K, number>

/**
 * An apply run's counts. The five failure kinds always sum to `failed`: every refusal is counted once in `failed` and
 * once in its own kind, so the event can say what went wrong without any text, model id or bot id. `tallyBody` names
 * the counts the way the event sends them.
 */
export type ApplyTally = Tally<ApplyFailure>

/** Why one bulk pause or resume did not land: the computer did not confirm the flag, or the call itself failed. */
export type PauseFailure = 'unconfirmed' | 'error'

/** A bulk pause run's counts. Its two failure kinds always sum to `failed`. */
export type PauseTally = Tally<PauseFailure>

export const runTally = (requested: number): ApplyTally => ({
  requested,
  applied: 0,
  failed: 0,
  modelMissing: 0,
  catalogUnreadable: 0,
  settingsRejected: 0,
  hostGuard: 0,
  saveError: 0,
})

export const pauseTally = (requested: number): PauseTally => ({
  requested,
  applied: 0,
  failed: 0,
  unconfirmed: 0,
  error: 0,
})

/** One save that landed. */
export const countApplied = <K extends string>(tally: Tally<K>) => {
  tally.applied += 1
}

/** One save that did not: counted in `failed` and in the kind that stopped it. */
export const countFailure = <K extends string>(tally: Tally<K>, failure: K) => {
  const counts = tally as Record<K, number>
  tally.failed += 1
  counts[failure] += 1
}

/**
 * An apply tally as `model_manager_applied` sends it. The catalog names the counts in snake_case, so each kind has a
 * wire name of its own; the five still always sum to `failed`.
 */
export const tallyBody = (tally: ApplyTally) => ({
  requested: tally.requested,
  applied: tally.applied,
  failed: tally.failed,
  model_missing: tally.modelMissing,
  catalog_unreadable: tally.catalogUnreadable,
  settings_rejected: tally.settingsRejected,
  host_guard: tally.hostGuard,
  save_error: tally.saveError,
})

/**
 * How many checked bots the current filter hides. They stay checked, and Apply leaves them
 * alone: what the user cannot see is never written, so a filtered list can't hide a save.
 */
export const hiddenCheckedCount = (items: RosterItem[], shown: RosterItem[], checked: Set<string>) => {
  const shownKeys = new Set(shown.map((i) => refKey(i.ref)))
  const itemKeys = new Set(items.map((i) => refKey(i.ref)))
  return [...checked].filter((key) => !shownKeys.has(key) && itemKeys.has(key)).length
}

/**
 * What Apply will do right now: the bots it will write (`chosen` — checked and still visible),
 * how many checked bots the filter hides (`hiddenCount`, they stay checked and untouched), and
 * how many checked keys still exist (`totalChecked`, the toolbar count). Apply targets only
 * `chosen`, so a filtered list can't hide a save.
 */
export const applyTargets = (items: RosterItem[], shown: RosterItem[], checked: Set<string>) => ({
  chosen: filterChecked(shown, checked),
  hiddenCount: hiddenCheckedCount(items, shown, checked),
  totalChecked: filterChecked(items, checked).length,
})

/** `checked` with `key` turned on or off: a new set, so React state stays immutable. */
export const toggleKey = (checked: Set<string>, key: string, on: boolean) => {
  const next = new Set(checked)
  if (on) next.add(key)
  else next.delete(key)
  return next
}

/** One filterable provider in the Bot Manager's filter: a bot's agent (`backend`), named as hello names it. */
export type ProviderOption = { id: string; name: string }

/**
 * The providers the sheet's filter offers: every agent the given bots actually run, in hello's
 * order, each named the way the model picker names it. Derived from the bots present, never a
 * hardcoded list, so a roster on agents this build doesn't know still filters; an agent hello
 * doesn't name shows its raw id. `''` (all providers) is the menu's first row, not one of these.
 */
export const providerOptions = (items: RosterItem[], backends: ReadonlyArray<{ id: string; name: string }>): ProviderOption[] => {
  const present = new Set(items.map((i) => i.bot.backend))
  const known = backends.filter((b) => present.has(b.id)).map((b) => ({ id: b.id, name: b.name }))
  const missing = [...present].filter((id) => !backends.some((b) => b.id === id)).sort().map((id) => ({ id, name: id }))
  return [...known, ...missing]
}

/**
 * The patch a bulk pause or resume writes for one bot: `{ id, paused }` only, so a host that
 * understands the field keeps every other setting. A host that does not is answered by `pauseEcho`.
 */
export const pausePatch = (botId: string, paused: boolean) => ({ id: botId, paused })

/**
 * The bots a running batch may still write, in the order it captured them. A bot the filter
 * has hidden since that capture is dropped: the notice says no action touches a hidden bot,
 * and this write has not been sent yet.
 */
export const remainingTargets = (chosen: readonly RosterItem[], shownNow: ReadonlySet<string>): RosterItem[] =>
  chosen.filter((item) => shownNow.has(refKey(item.ref)))

/** How a pause the host already answered is counted. `show` is whether the row text is still drawn. */
export type PauseCount = { tally: 'applied' | 'failed'; show: boolean }

/**
 * A finished pause call. The host has already changed the bot, so the echo is counted even when
 * the sheet closed or the model pick changed while the request was in flight. `show` only decides
 * whether the row text is drawn.
 */
export const countedPause = (echoApplied: boolean, show: boolean): PauseCount => ({
  tally: echoApplied ? 'applied' : 'failed',
  show,
})

/** The segments of a bot's model path, joined the way the row already shows them. */
const PATH_SEPARATOR = '->'

/**
 * The agent's display name as the model picker names it, or null for one hello doesn't name — the
 * caller then shows the raw id it runs under, so a path is never left blank.
 */
export const agentNameOf = (backends: ReadonlyArray<{ id: string; name: string }>, backend: unknown): string | null =>
  typeof backend === 'string' ? (backends.find((b) => b.id === backend)?.name ?? null) : null

/** The computer this row's bot runs on, not the window's first computer. */
export const computerBackends = (
  item: { store: { hello?: { backends?: ReadonlyArray<{ id: string; name: string; loginProfiles?: { id: string; name: string | null }[] | null }> } | null } },
): ReadonlyArray<{ id: string; name: string; loginProfiles?: { id: string; name: string | null }[] | null }> =>
  item.store.hello?.backends ?? []

/**
 * The name of the login profile a bot runs on, when it picks one and the computer has named it. The
 * computer's own login has no id, so it adds nothing; a profile the computer hasn't named yet has
 * no name to show, so it adds nothing either.
 *
 * This is the same lookup as #609's shared/model-path.ts (`apps/desktop/src/shared/model-path.ts`),
 * kept here as an independent copy: neither branch imports the other, so either merge order is
 * correct and neither PR depends on the other.
 */
export const loginNameOf = (
  backends: ReadonlyArray<{ id: string; loginProfiles?: { id: string; name: string | null }[] | null }>,
  backend: unknown,
  loginProfile: unknown,
): string | null => {
  if (typeof backend !== 'string' || typeof loginProfile !== 'string' || !loginProfile) return null
  const profile = backends.find((b) => b.id === backend)?.loginProfiles?.find((p) => p.id === loginProfile)
  return profile?.name?.trim() || null
}

/**
 * The bot's current agent and model path for the row's small line, the way Ryan asked to see it:
 * agent, the login profile when it picks one, and the model id, joined with `->`.
 * `OpenCode->Work->opendesign/deepseek-v4.1-flash-eco`. A custom-command bot or one whose model
 * isn't readable shows nothing rather than a wrong guess.
 */
export const rowModelPath = (
  bot: { backend?: unknown; model?: unknown },
  agentName: string | null | undefined,
  loginName?: string | null,
): string | null => {
  if (typeof bot.backend !== 'string' || bot.backend === 'custom') return null
  if (typeof bot.model !== 'string' || !bot.model.trim()) return null
  const agent = agentName && agentName.trim() ? agentName.trim() : bot.backend
  const login = loginName?.trim()
  return [agent, ...(login ? [login] : []), bot.model.trim()].join(PATH_SEPARATOR)
}

/**
 * The model path as search words, so the manager can find a bot by what it runs: the whole path,
 * each segment of it, each part of the model id, the id read as words, and the model's own name
 * read as words. A custom-command bot or one whose model isn't readable adds nothing.
 */
export const modelPathWords = (
  bot: { backend?: unknown; model?: unknown },
  agentName: string | null | undefined,
  loginName?: string | null,
): string[] => {
  const path = rowModelPath(bot, agentName, loginName)
  if (!path) return []
  // The model id itself, not the tail of the joined path: a login's name may hold the separator.
  const model = (bot.model as string).trim()
  const asWords = (text: string) => text.replace(/[/_-]+/g, ' ')
  return [
    path,
    ...path.split(PATH_SEPARATOR),
    ...model.split('/'),
    asWords(model),
    ...(model.includes('/') ? [asWords(model.slice(model.indexOf('/') + 1))] : []),
  ]
}

/** The Bot Manager sheet's smallest usable size: every control reachable, list still scrollable. */
export const SHEET_MIN = { width: 480, height: 420 } as const

/** A dragged or re-measured sheet size, clamped to the bounds and the main window. */
export const clampSheetSize = (width: number, height: number, viewportWidth: number, viewportHeight: number) => {
  // 48 matches .modal-content's own max-width/max-height (calc(100vw|vh - 48px)).
  const maxWidth = Math.max(SHEET_MIN.width, viewportWidth - 48)
  const maxHeight = Math.max(SHEET_MIN.height, viewportHeight - 48)
  return {
    width: Math.round(Math.min(Math.max(width, SHEET_MIN.width), maxWidth)),
    height: Math.round(Math.min(Math.max(height, SHEET_MIN.height), maxHeight)),
  }
}

/**
 * The size a live drag proposes: anchored to the drag's START size, never to the already-updated
 * live one — pointer moves arrive as cumulative deltas, so anchoring to the live size would
 * compound every event (the runaway-drag bug the GLM review caught). The edge or corner decides
 * which way dragging grows it.
 */
export const resizeFrom = (
  kind: 'left' | 'right' | 'bottom' | 'corner-br' | 'corner-bl',
  anchor: { width: number; height: number },
  dx: number,
  dy: number,
  viewportWidth: number,
  viewportHeight: number,
) => {
  const growsWest = kind === 'left' || kind === 'corner-bl'
  const growsDown = kind !== 'left' && kind !== 'right'
  // The bottom handle is height only, the same rule stepSize already uses for its arrow keys.
  const growsAcross = kind !== 'bottom'
  return clampSheetSize(
    anchor.width + (growsAcross ? (growsWest ? -dx : dx) : 0),
    anchor.height + (growsDown ? dy : 0),
    viewportWidth,
    viewportHeight,
  )
}

/**
 * One arrow-key step on a handle: ±16 on the axis that handle advertises, nothing on the axis it
 * doesn't (the bottom handle says "height", so its Left/Right do nothing).
 */
export const stepSize = (
  kind: 'left' | 'right' | 'bottom' | 'corner-br' | 'corner-bl',
  size: { width: number; height: number },
  key: string,
  viewportWidth: number,
  viewportHeight: number,
) => {
  const d = 16
  const growsWest = kind === 'left' || kind === 'corner-bl'
  const horizontal = kind !== 'bottom'
  // A side handle is width only, as `resizeFrom` drags it; the arrows there must not change height.
  const vertical = kind !== 'left' && kind !== 'right'
  let dw = 0
  let dh = 0
  if (horizontal && key === 'ArrowLeft') dw = growsWest ? d : -d
  if (horizontal && key === 'ArrowRight') dw = growsWest ? -d : d
  if (vertical && key === 'ArrowDown') dh = d
  if (vertical && key === 'ArrowUp') dh = -d
  return clampSheetSize(size.width + dw, size.height + dh, viewportWidth, viewportHeight)
}

/**
 * The sheet's opening size, from what Ryan asked it to be: wide enough that the longest bot name
 * reads on one line (~460px of chrome around the text), never narrower than the original 640, and
 * about three quarters of the main window's height.
 */
export const defaultSheetSize = (names: string[], measure: (text: string) => number, viewportWidth: number, viewportHeight: number) => {
  const longest = names.reduce((max, name) => Math.max(max, measure(name)), 0)
  const wanted = Math.max(640, Math.round(460 + longest))
  const height = Math.round(Math.min(viewportHeight - 48, Math.max(560, viewportHeight * 0.78)))
  return clampSheetSize(wanted, height, viewportWidth, viewportHeight)
}
