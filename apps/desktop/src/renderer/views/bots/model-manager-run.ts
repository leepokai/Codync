// The Bot Manager's batches: the calls they make to each bot's computer, and the run bookkeeping that decides which of
// them may still write. The view keeps its rows and words; this module keeps the network.

import type { AgentModels } from '@shared/agent-models'
import type { RosterItem } from '../../store/app-model'
import { refKey } from '../../store/bot-ref.ts'
import { pauseEcho } from '../../../shared/old-host.ts'
import {
  applyPatch,
  catalogRequest,
  countApplied,
  countFailure,
  countedPause,
  loginProfileFor,
  needsCatalog,
  pausePatch,
  pauseTally,
  planRows,
  remainingTargets,
  runTally,
  type ApplyPlan,
  type ApplyTally,
  type CatalogCheck,
  type PauseTally,
} from './model-manager-logic.ts'

/** What one row says when its call is over: a tick and a word, or the reason it did not land. */
export type BatchOutcome = { ok: boolean; text: string }

/**
 * One batch as it runs: `live` gates every write and every row it draws, and `open` says whether the sheet is still
 * there at all. A pick change makes a run stale (`live` false) but leaves the sheet open, so an applied bot still
 * leaves the selection; a closed sheet makes the run stale and closed.
 */
export type BatchRun = {
  live: () => boolean
  open: () => boolean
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
  return {
    cancel: () => {
      token += 1
    },
    close: () => {
      open = false
    },
    begin: () => {
      if (busy || !open) return null
      busy = true
      const mine = token
      const live = () => open && token === mine
      return { live, open: () => open, done: () => { busy = false } }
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
    try {
      client = await item.store.ready()
    } catch (e) {
      // The link never woke. A bot the filter hid while it was waking is left alone, like one hidden before the
      // wait, so its failure is not counted. Nothing was sent, so this is the only place a wake failure lands.
      if (remainingTargets([item], shownNow()).length === 0) continue
      countFailure(tally, 'error')
      if (run.live()) report(key, { ok: false, text: words.error(e) })
      continue
    }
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
 * Apply one agent, model and its options to the chosen bots, one at a time, in roster order. Catalogs are read once
 * per computer and login, then each row is checked (`planRows`) and, when it may be saved, written through its own
 * computer. A bot the filter hid since the batch started is skipped; a run that went stale stops before its next
 * write. `report` is called only for rows the run may still draw. The applied keys come back so the view can take
 * them out of its selection, even when the run went stale while the sheet stayed open.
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
  const catalogs: Record<string, CatalogCheck> = {}
  // A computer is read once per login: two of its bots on different profiles can see different models, so the
  // catalog check must use the same profile the save will keep.
  const catalogKey = (item: RosterItem) => `${item.ref.computerId}\u0000${loginProfileFor(item.bot, plan.backend) ?? ''}`

  if (needsCatalog(plan.backend, plan.model, plan.options)) {
    for (const item of plan.items) {
      if (!run.live()) return { tally, appliedKeys }
      if (remainingTargets([item], shownNow()).length === 0) continue
      const key = catalogKey(item)
      if (key in catalogs) continue
      const loginProfile = loginProfileFor(item.bot, plan.backend)
      catalogs[key] = await item.store
        .ready()
        .then(async (client): Promise<CatalogCheck> => {
          // The wait for a reconnect may outlast the run: re-check before anything is read.
          if (!run.live()) return { kind: 'error' }
          // A new read, not the list the computer kept: a kept list may be minutes old and would judge this save
          // against models the agent no longer offers (or miss ones it added).
          const catalog = await client.call<AgentModels>('agentModels', catalogRequest(plan.backend, loginProfile), 300_000)
          return { kind: 'ok', catalog }
        })
        .catch((): CatalogCheck => ({ kind: 'error' }))
    }
  }

  for (const row of planRows(plan, (item) => catalogs[catalogKey(item)] ?? { kind: 'none' })) {
    if (!run.live()) return { tally, appliedKeys }
    const key = refKey(row.item.ref)
    if (remainingTargets([row.item], shownNow()).length === 0) continue
    if (!row.ok) {
      countFailure(tally, row.refusal)
      report(key, { ok: false, text: row.reason })
      continue
    }
    // An older host cannot make the login expectation atomic with its save, so fail this row rather than silently
    // restoring the login the catalog check used.
    if (row.item.store.hello?.modelManagerApplyGuard !== true) {
      countFailure(tally, 'hostGuard')
      report(key, { ok: false, text: words.guard(row.item.computer.name) })
      continue
    }
    // The patch pins the login whose catalog was checked. The host requires that login to still be current under
    // the save lock, so a change from another window or device is never overwritten.
    let patch: Record<string, unknown>
    let client: Awaited<ReturnType<RosterItem['store']['ready']>>
    try {
      patch = applyPatch(row.item, plan)
      client = await row.item.store.ready()
    } catch (e) {
      // The patch could not be built, or the link never woke. A row the filter hid while it was waking is left
      // alone, like one hidden before the wait, so its failure is not counted. Nothing was sent, so these are the
      // only failures that land before a write.
      if (remainingTargets([row.item], shownNow()).length === 0) continue
      countFailure(tally, 'saveError')
      if (run.live()) report(key, { ok: false, text: words.error(e) })
      continue
    }
    // The wait may outlast the run, or the filter may have hidden this bot: re-check before anything is sent.
    if (!run.live()) continue
    if (remainingTargets([row.item], shownNow()).length === 0) continue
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
