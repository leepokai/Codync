// The Bot Manager's batches: the calls they make to each bot's computer, and the run bookkeeping that decides which of
// them may still write. The view keeps its rows and words; this module keeps the network.

import type { RosterItem } from '../../store/app-model'
import { refKey } from '../../store/bot-ref.ts'
import { pauseEcho } from '../../../shared/old-host.ts'
import {
  applyPatch,
  checkRequest,
  countApplied,
  countFailure,
  countedPause,
  loginProfileFor,
  needsCheck,
  pausePatch,
  pauseTally,
  planRows,
  remainingTargets,
  runTally,
  type ApplyPlan,
  type ApplyTally,
  type CheckAnswer,
  type PauseTally,
  type RowCheck,
} from './model-manager-logic.ts'

/** What one row says when its call is over: a tick and a word, or the reason it did not land. */
export type BatchOutcome = { ok: boolean; text: string }

/**
 * One batch as it runs: `live` gates every write and every row it draws, `open` says whether the sheet is still
 * there at all, and `dead` resolves the moment the run goes stale — the channel has no cancel, so an in-flight
 * catalog read races it rather than holding the batch (and the sheet's `applying`) for its whole patience.
 * A pick change makes a run stale (`live` false) but leaves the sheet open, so an applied bot still
 * leaves the selection; a closed sheet makes the run stale and closed.
 */
export type BatchRun = {
  live: () => boolean
  open: () => boolean
  dead: Promise<void>
  done: () => void
}

/**
 * One sheet's batches. A second batch starts only after the first finished, a changed pick makes the batch in flight
 * stale, and a closed sheet makes even a wake-up write stale. These flags live here, not in the view, so the sheet
 * itself holds no run or network state.
 */
export type BatchRuns = {
  /** A pick changed: nothing from the batch in flight writes or draws any more. */
  cancel: () => void
  /** The sheet closed: a write that wakes after this never lands. */
  close: () => void
  /** Starts a batch, or answers null while one still runs. */
  begin: () => BatchRun | null
}

export const createBatchRuns = (): BatchRuns => {
  let busy = false
  let open = true
  let token = 0
  let endDead: (() => void) | null = null
  const stale = () => {
    token += 1
    endDead?.()
    endDead = null
  }
  return {
    cancel: stale,
    close: () => {
      open = false
      stale()
    },
    begin: () => {
      if (busy || !open) return null
      busy = true
      const mine = token
      const dead = new Promise<void>((resolve) => {
        endDead = resolve
      })
      const live = () => open && token === mine
      return { live, open: () => open, dead, done: () => { busy = false; endDead = null } }
    },
  }
}

/** The words the batches report with, already translated by the view. */
export type BatchWords = {
  /** `Paused` or `Resumed`, for a pause the computer confirmed. */
  pauseText: (paused: boolean) => string
  /** `Not applied on this computer`: the computer answered without confirming the flag. */
  notApplied: string
  /** `Applied`, for a model the computer saved. */
  applied: string
  /** The ask to update an older host. */
  guard: (computer: string) => string
  /** A failed call's own words. */
  error: (e: unknown) => string
}

/**
 * Pause or resume every chosen bot, one at a time, in roster order, each as `{ id, paused }` through that row's own
 * computer. A bot the filter hid since the batch started is skipped, and a write that wakes after the sheet closed or
 * the pick changed never lands. `report` is called only for rows the run may still draw, so a closed sheet sets no
 * state. The host's echo decides the tally: a call that succeeded without confirming the flag is `unconfirmed`, not
 * applied, and a call that failed is `error`.
 */
export const pauseBatch = async (
  chosen: readonly RosterItem[],
  paused: boolean,
  run: BatchRun,
  shownNow: () => ReadonlySet<string>,
  words: Pick<BatchWords, 'pauseText' | 'notApplied' | 'error'>,
  report: (key: string, outcome: BatchOutcome) => void,
): Promise<PauseTally> => {
  const tally = pauseTally(chosen.length)
  for (const item of chosen) {
    if (!run.live()) return tally
    const key = refKey(item.ref)
    if (remainingTargets([item], shownNow()).length === 0) continue
    let client: Awaited<ReturnType<RosterItem['store']['ready']>>
    // The wait for a reconnect may outlast the run: `run.dead` ends it here, as the catalog check's does.
    const waking = item.store
      .ready()
      .then((c) => ({ c }))
      .catch((e) => ({ e }))
    const woke = await Promise.race([waking, run.dead.then(() => null)])
    if (!woke) continue
    if ('e' in woke) {
      // The link never woke. A bot the filter hid while it was waking is left alone, like one hidden before the
      // wait, so its failure is not counted. Nothing was sent, so this is the only place a wake failure lands.
      if (!run.live() || remainingTargets([item], shownNow()).length === 0) continue
      countFailure(tally, 'error')
      report(key, { ok: false, text: words.error(woke.e) })
      continue
    }
    client = woke.c
    // The wait may outlast the run, or the filter may have hidden this bot: re-check before anything is sent.
    if (!run.live()) continue
    if (remainingTargets([item], shownNow()).length === 0) continue
    try {
      const res = await client.call('updateBot', pausePatch(item.ref.botId, paused))
      // The host has already answered. Count that echo even if the sheet closed while it was in flight.
      const result = countedPause(pauseEcho(paused, res).applied, run.live())
      if (result.tally === 'applied') countApplied(tally)
      else countFailure(tally, 'unconfirmed')
      if (result.show) {
        report(key, {
          ok: result.tally === 'applied',
          text: result.tally === 'applied' ? words.pauseText(paused) : words.notApplied,
        })
      }
    } catch (e) {
      countFailure(tally, 'error')
      if (run.live()) report(key, { ok: false, text: words.error(e) })
    }
  }
  return tally
}

/**
 * Apply one agent, model and its options to the chosen bots, one at a time, in roster order. Each computer's own check
 * is asked once per login (`checkModelOptions`, the host's judgement), then each row is decided (`planRows`) and, when
 * it may be saved, written through its own computer. A bot the filter hid since the batch started is skipped; a run
 * that went stale stops before its next write. `report` is called only for rows the run may still draw. The applied
 * keys come back so the view can take them out of its selection, even when the run went stale while the sheet stayed
 * open.
 */
export const applyBatch = async (
  plan: ApplyPlan,
  run: BatchRun,
  shownNow: () => ReadonlySet<string>,
  words: Pick<BatchWords, 'applied' | 'guard' | 'error'>,
  report: (key: string, outcome: BatchOutcome) => void,
): Promise<{ tally: ApplyTally; appliedKeys: string[] }> => {
  const tally = runTally(plan.items.length)
  const appliedKeys: string[] = []
  const checks: Record<string, RowCheck> = {}
  // A computer is asked once per login: two of its bots on different profiles can be offered different models, so the
  // check must use the same profile the save will keep.
  const checkKey = (item: RosterItem) => `${item.ref.computerId}\u0000${loginProfileFor(item.bot, plan.backend) ?? ''}`
  const checkOf = (item: RosterItem): RowCheck => checks[checkKey(item)] ?? { kind: 'none' }
  // Keys every checked bot was hidden from while its computer was asked. Marked only after the whole pass, so a
  // key a later visible bot shares keeps that bot's real answer.
  const hiddenKeys = new Set<string>()

  if (needsCheck(plan)) {
    for (const item of plan.items) {
      if (!run.live()) return { tally, appliedKeys }
      const key = checkKey(item)
      if (key in checks) continue
      if (remainingTargets([item], shownNow()).length === 0) {
        hiddenKeys.add(key)
        continue
      }
      const loginProfile = loginProfileFor(item.bot, plan.backend)
      // The read is raced against the run: the channel has no cancel, so a changed pick or a closed
      // sheet ends the wait here instead of holding the batch — and the sheet's `applying` — for the
      // read's whole patience. The read itself keeps running, but its late answer lands nowhere.
      const asked = item.store
        .ready()
        .then(async (client): Promise<RowCheck> => {
          // The wait for a reconnect may outlast the run: re-check before anything is asked.
          if (!run.live()) return { kind: 'none' }
          // An older host has no check to answer and no atomic login guard either: its rows are refused by the write
          // below, with the ask to update, rather than told their catalog couldn't be read.
          if (item.store.hello?.modelManagerApplyGuard !== true) return { kind: 'ok' }
          // The host reads a fresh list for this, and judges the pick by it: the client keeps no copy of that rule.
          const answer = await client.call<CheckAnswer>('checkModelOptions', checkRequest(plan, loginProfile), 300_000)
          return answer.ok ? { kind: 'ok' } : { kind: 'refused', refusal: answer.refusal }
        })
        .catch((e): RowCheck => ({ kind: 'error', error: e }))
      checks[key] = await Promise.race([asked, run.dead.then((): RowCheck => ({ kind: 'hidden' }))])
    }
    // A computer every checked bot was hidden from was never asked: its rows are never reached, not
    // failed reads, if the filter shows them again by the save loop.
    for (const key of hiddenKeys) if (!(key in checks)) checks[key] = { kind: 'hidden' }
  }

  for (const row of planRows(plan, checkOf)) {
    if (!run.live()) return { tally, appliedKeys }
    const key = refKey(row.item.ref)
    if (remainingTargets([row.item], shownNow()).length === 0) continue
    // Hidden while its computer was asked and back by now: nothing was ever asked for it, so it is
    // neither written nor failed — it stays checked for a retry, like a row the run never reached.
    // Gated on the markers, so a plan that asked nothing never reads a check key here.
    if (hiddenKeys.size > 0 && checkOf(row.item).kind === 'hidden') continue
    if (!row.ok) {
      countFailure(tally, row.refusal)
      // A catalog read that failed shows its own error, the way a failed save does. The count keeps
      // the read's kind either way, and a row's text never reaches analytics.
      const check = checkOf(row.item)
      report(key, { ok: false, text: check.kind === 'error' ? words.error(check.error) : row.reason })
      continue
    }
    // The patch pins the login the check used. The host requires that login to still be current under the save lock,
    // so a change from another window or device is never overwritten.
    let patch: Record<string, unknown>
    let client: Awaited<ReturnType<RosterItem['store']['ready']>>
    try {
      patch = applyPatch(row.item, plan)
    } catch (e) {
      // The patch could not be built. A row the filter hid since is left alone, like one hidden before the wait,
      // so its failure is not counted. Nothing was sent, so this is the only failure that lands before a write.
      if (remainingTargets([row.item], shownNow()).length === 0) continue
      countFailure(tally, 'saveError')
      if (run.live()) report(key, { ok: false, text: words.error(e) })
      continue
    }
    // The wait for a reconnect may outlast the run: `run.dead` ends it here, as the catalog check's does, so one
    // offline computer cannot hold the rest of the batch (and the sheet's `applying`) for its whole patience.
    const waking = row.item.store
      .ready()
      .then((c) => ({ c }))
      .catch((e) => ({ e }))
    const woke = await Promise.race([waking, run.dead.then(() => null)])
    if (!woke) continue
    if ('e' in woke) {
      if (!run.live() || remainingTargets([row.item], shownNow()).length === 0) continue
      countFailure(tally, 'saveError')
      report(key, { ok: false, text: words.error(woke.e) })
      continue
    }
    client = woke.c
    // The wait may outlast the run, or the filter may have hidden this bot: re-check before anything is sent.
    if (!run.live()) continue
    if (remainingTargets([row.item], shownNow()).length === 0) continue
    // Checked after the wait for the computer: cached bots show before `hello` answers, and an older host is the only
    // one refused here, never a current host that had not connected yet.
    if (row.item.store.hello?.modelManagerApplyGuard !== true) {
      countFailure(tally, 'hostGuard')
      report(key, { ok: false, text: words.guard(row.item.computer.name) })
      continue
    }
    try {
      await client.call('updateBot', patch)
      countApplied(tally)
      appliedKeys.push(key)
      if (run.live()) report(key, { ok: true, text: words.applied })
    } catch (e) {
      countFailure(tally, 'saveError')
      if (run.live()) report(key, { ok: false, text: words.error(e) })
    }
  }
  return { tally, appliedKeys }
}
