import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { RosterItem } from '../../store/app-model'
import { applyBatch, createBatchRuns, pauseBatch, type BatchOutcome } from './model-manager-run.ts'
import { runTally, countApplied, countFailure, tallyBody, type ApplyPlan } from './model-manager-logic.ts'

/** The words the sheet passes a batch, as the view translates them. */
const words = {
  pauseText: (paused: boolean) => (paused ? 'Paused' : 'Resumed'),
  notApplied: 'Not applied on this computer',
  applied: 'Applied',
  guard: (computer: string) => `Update Codync on ${computer} to apply models safely`,
  error: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}

type Call = { method: string; body: Record<string, unknown> }

/**
 * A roster row whose computer answers through `answer`, recording every call. `before` runs while the link wakes,
 * so a test can cancel the run in that window. `hello` is what the computer said about itself; `computer` names it,
 * so rows on different computers don't share a catalog.
 */
const row = (
  botId: string,
  answer: (method: string, body: Call['body']) => unknown,
  options: { before?: () => Promise<void>; hello?: Record<string, unknown>; computer?: string } = {},
) => {
  const calls: Call[] = []
  const client = {
    call: async (method: string, body: Record<string, unknown>) => {
      calls.push({ method, body })
      return answer(method, body)
    },
  }
  const store = {
    hello: options.hello ?? { modelManagerApplyGuard: true },
    ready: async () => {
      if (options.before) await options.before()
      return client
    },
  }
  const computer = options.computer ?? 'mac'
  const item = {
    ref: { computerId: computer, botId },
    bot: { id: botId, name: botId, backend: 'claude', loginProfile: null, lastMessage: null },
    computer: { id: computer, name: computer },
    store,
  } as unknown as RosterItem
  return { item, calls }
}

/** Nothing hidden: every checked row the batch captured is still shown. */
const allShown = (items: RosterItem[]) => () => new Set(items.map((i) => `${i.ref.computerId}/${i.ref.botId}`))

/** A run already started, for the tests that only need one. */
const started = () => {
  const runs = createBatchRuns()
  const run = runs.begin()
  assert.ok(run, 'the first batch starts')
  return { runs, run }
}

test('one batch at a time: a second begin waits, a cancel goes stale and a closed sheet refuses', () => {
  const runs = createBatchRuns()
  const first = runs.begin()
  assert.ok(first)
  assert.equal(runs.begin(), null, 'a batch still running is not started twice')
  assert.deepEqual([first.live(), first.open()], [true, true])

  runs.cancel()
  assert.deepEqual([first.live(), first.open()], [false, true], 'a changed pick is stale but the sheet stays open')
  first.done()
  const second = runs.begin()
  assert.ok(second, 'the next batch starts once the first is done')

  runs.close()
  assert.deepEqual([second.live(), second.open()], [false, false], 'a closed sheet is stale and closed')
  assert.equal(runs.begin(), null, 'a closed sheet starts nothing')
})

test('a pause the computer confirmed is applied, with the patch the pause change sends', async () => {
  const { item, calls } = row('b1', () => ({ bot: { paused: true } }))
  const { run } = started()
  const reported: Record<string, BatchOutcome> = {}
  const tally = await pauseBatch([item], true, run, allShown([item]), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, { requested: 1, applied: 1, failed: 0, unconfirmed: 0, error: 0 })
  assert.deepEqual(calls, [{ method: 'updateBot', body: { id: 'b1', paused: true } }])
  assert.deepEqual(reported, { 'mac/b1': { ok: true, text: 'Paused' } })
})

test('a computer that answers without the flag is unconfirmed, not applied and not an error', async () => {
  const { item } = row('b1', () => ({ bot: {} }))
  const { run } = started()
  const reported: Record<string, BatchOutcome> = {}
  const tally = await pauseBatch([item], false, run, allShown([item]), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, { requested: 1, applied: 0, failed: 1, unconfirmed: 1, error: 0 })
  assert.deepEqual(reported, { 'mac/b1': { ok: false, text: 'Not applied on this computer' } })
})

test('a pause call that failed is its own kind, not the echo failure', async () => {
  const { item } = row('b1', () => {
    throw new Error('Your computer is offline.')
  })
  const { run } = started()
  const reported: Record<string, BatchOutcome> = {}
  const tally = await pauseBatch([item], true, run, allShown([item]), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, { requested: 1, applied: 0, failed: 1, unconfirmed: 0, error: 1 })
  assert.deepEqual(reported, { 'mac/b1': { ok: false, text: 'Your computer is offline.' } })
})

test('a pause batch counts each row once, and a hidden row is left alone', async () => {
  const confirmed = row('b1', () => ({ bot: { paused: true } }))
  const failed = row('b2', () => {
    throw new Error('nope')
  })
  const hidden = row('b3', () => ({ bot: { paused: true } }))
  const items = [confirmed.item, failed.item, hidden.item]
  const { run } = started()
  const shown = () => new Set(['mac/b1', 'mac/b2'])
  const tally = await pauseBatch(items, true, run, shown, words, () => {})

  assert.deepEqual(tally, { requested: 3, applied: 1, failed: 1, unconfirmed: 0, error: 1 })
  assert.equal(hidden.calls.length, 0, 'a bot the filter hides is never sent a write')
})

test('a pause whose computer never woke is an error for a row still shown', async () => {
  const { item, calls } = row('b1', () => ({ bot: { paused: true } }), {
    before: async () => {
      throw new Error('Your computer is offline.')
    },
  })
  const { run } = started()
  const reported: Record<string, BatchOutcome> = {}
  const tally = await pauseBatch([item], true, run, allShown([item]), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, { requested: 1, applied: 0, failed: 1, unconfirmed: 0, error: 1 })
  assert.deepEqual(reported, { 'mac/b1': { ok: false, text: 'Your computer is offline.' } })
  assert.deepEqual(calls, [])
})

test('a pause whose computer never woke for a row the filter has since hidden is left alone', async () => {
  let shown = new Set(['mac/b1'])
  const { item, calls } = row('b1', () => ({ bot: { paused: true } }), {
    before: async () => {
      // The filter hides the row while its link is still waking, then the wait fails.
      shown = new Set()
      throw new Error('Your computer is offline.')
    },
  })
  const { run } = started()
  const reported: Record<string, BatchOutcome> = {}
  const tally = await pauseBatch([item], true, run, () => shown, words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, { requested: 1, applied: 0, failed: 0, unconfirmed: 0, error: 0 }, 'a hidden row is not a failure')
  assert.deepEqual(reported, {}, 'a hidden row is not drawn')
  assert.deepEqual(calls, [])
})

test('a pause whose run went stale while the link woke never writes, even though the host would answer', async () => {
  const { runs, run } = started()
  const { item, calls } = row('b1', () => ({ bot: { paused: true } }), { before: async () => runs.cancel() })
  const tally = await pauseBatch([item], true, run, allShown([item]), words, () => {})

  assert.deepEqual(tally, { requested: 1, applied: 0, failed: 0, unconfirmed: 0, error: 0 })
  assert.deepEqual(calls, [])
})

test('a link that never wakes does not hold the batch once its run is gone', async () => {
  const { runs, run } = started()
  // A reconnect that hangs far past any patience: only the run ending can release the batch.
  const { item, calls } = row('b1', () => ({ bot: { paused: true } }), { before: () => new Promise(() => {}) })
  const pending = pauseBatch([item], true, run, allShown([item]), words, () => {})
  runs.cancel()

  assert.deepEqual(
    await Promise.race([pending, new Promise((resolve) => setImmediate(() => resolve('still waiting')))]),
    { requested: 1, applied: 0, failed: 0, unconfirmed: 0, error: 0 },
    'a cancelled run does not wait out the reconnect',
  )
  assert.deepEqual(calls, [])
})

test('an apply with the agent default writes the patch without asking a computer to check', async () => {
  const { item, calls } = row('b1', () => ({ bot: {} }))
  const { run } = started()
  const plan: ApplyPlan = { items: [item], backend: 'claude', model: null, options: {} }
  const reported: Record<string, BatchOutcome> = {}
  const { tally, appliedKeys } = await applyBatch(plan, run, allShown([item]), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, { requested: 1, applied: 1, failed: 0, modelMissing: 0, catalogUnreadable: 0, settingsRejected: 0, hostGuard: 0, saveError: 0 })
  assert.deepEqual(appliedKeys, ['mac/b1'])
  assert.deepEqual(calls.map((c) => c.method), ['updateBot'])
  assert.deepEqual(calls[0]?.body, {
    id: 'b1',
    backend: 'claude',
    loginProfile: null,
    expectedBackend: 'claude',
    expectedLoginProfile: null,
    model: null,
    modelOptions: {},
    command: null,
  })
  assert.deepEqual(reported, { 'mac/b1': { ok: true, text: 'Applied' } })
})

test('an apply asks the host once per login, then saves each row it allowed', async () => {
  const one = row('b1', () => ({ ok: true }))
  const two = row('b2', () => ({ ok: true }))
  // One computer, one login: the second row reuses the first answer.
  const items = [one.item, two.item]
  const { run } = started()
  const plan: ApplyPlan = { items, backend: 'claude', model: 'opus', options: {} }
  const { tally } = await applyBatch(plan, run, allShown(items), words, () => {})

  assert.equal(tally.applied, 2)
  assert.equal(one.calls.filter((c) => c.method === 'checkModelOptions').length, 1)
  assert.deepEqual(one.calls[0], { method: 'checkModelOptions', body: { backend: 'claude', model: 'opus', modelOptions: {} } })
  assert.deepEqual(two.calls.map((c) => c.method), ['updateBot'])
})

test('every refused row counts in its own kind, and nothing is written for it', async () => {
  // One computer each: a computer is checked once per login, so rows sharing one would share a verdict.
  const missing = row('b1', () => ({ ok: false, refusal: 'modelMissing' }), { computer: 'c1' })
  const unreadable = row('b2', () => {
    throw new Error('Your computer is offline.')
  }, { computer: 'c2' })
  const settings = row('b3', () => ({ ok: false, refusal: 'settingsRejected' }), { computer: 'c3' })
  const guarded = row('b4', () => ({ ok: true }), { hello: { modelManagerApplyGuard: false }, computer: 'c4' })
  const writing = row('b5', (method) => {
    if (method === 'checkModelOptions') return { ok: true }
    throw new Error('refused')
  }, { computer: 'c5' })
  const items = [missing.item, unreadable.item, settings.item, guarded.item, writing.item]
  const { run } = started()
  const plan: ApplyPlan = { items, backend: 'claude', model: 'opus', options: { effort: 'high' } }
  const reported: Record<string, BatchOutcome> = {}
  const { tally, appliedKeys } = await applyBatch(plan, run, allShown(items), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, {
    requested: 5,
    applied: 0,
    failed: 5,
    modelMissing: 1,
    catalogUnreadable: 1,
    settingsRejected: 1,
    hostGuard: 1,
    saveError: 1,
  })
  assert.deepEqual(appliedKeys, [])
  // A refused row is never written; the guard and the failed save are the only ones that reached updateBot.
  assert.deepEqual(guarded.calls.map((c) => c.method), [], 'an older host is asked nothing and refused before a save')
  assert.deepEqual(writing.calls.map((c) => c.method), ['checkModelOptions', 'updateBot'], 'the failed save is the one write')
  assert.match(reported['c1/b1']?.text ?? '', /Not available on c1/)
  assert.match(reported['c4/b4']?.text ?? '', /Update Codync on c4/)
  // A failed catalog read shows its own error, the way a failed save does — not the generic ask-to-check text.
  assert.equal(reported['c2/b2']?.text, 'Your computer is offline.')
})

test('an older host is refused with the ask to update only once the computer has answered', async () => {
  // After a restart, cached bots show before `hello` does: the guard must not fire on a current host that has not
  // connected yet, so the check comes after the wait, not before it.
  const { item, calls } = row('b1', () => ({ ok: true }), { hello: { modelManagerApplyGuard: false } })
  const { run } = started()
  const plan: ApplyPlan = { items: [item], backend: 'claude', model: null, options: {} }
  const reported: Record<string, BatchOutcome> = {}
  const { tally } = await applyBatch(plan, run, allShown([item]), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.equal(tally.hostGuard, 1)
  assert.deepEqual(reported, { 'mac/b1': { ok: false, text: 'Update Codync on mac to apply models safely' } })
  assert.deepEqual(calls, [], 'nothing is asked of a host that cannot apply safely')
})

test('a bot the filter hides is never asked about or written by an apply', async () => {
  const shown = row('b1', () => ({ ok: true }))
  const hidden = row('b2', () => ({ ok: true }))
  const items = [shown.item, hidden.item]
  const { run } = started()
  const plan: ApplyPlan = { items, backend: 'claude', model: 'opus', options: {} }
  const { tally } = await applyBatch(plan, run, () => new Set(['mac/b1']), words, () => {})

  assert.equal(tally.applied, 1)
  assert.deepEqual(hidden.calls, [])
})

test('an apply whose computer never woke is a save error for a row still shown', async () => {
  const { item, calls } = row('b1', () => ({ bot: {} }), {
    before: async () => {
      throw new Error('Your computer is offline.')
    },
  })
  const { run } = started()
  const plan: ApplyPlan = { items: [item], backend: 'claude', model: null, options: {} }
  const reported: Record<string, BatchOutcome> = {}
  const { tally, appliedKeys } = await applyBatch(plan, run, allShown([item]), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, {
    requested: 1,
    applied: 0,
    failed: 1,
    modelMissing: 0,
    catalogUnreadable: 0,
    settingsRejected: 0,
    hostGuard: 0,
    saveError: 1,
  })
  assert.deepEqual(appliedKeys, [])
  assert.deepEqual(reported, { 'mac/b1': { ok: false, text: 'Your computer is offline.' } })
  assert.deepEqual(calls, [])
})

test('an apply whose patch cannot be built counts that row as a save error and goes on', async () => {
  // A row the roster could not hydrate: building its patch throws before anything is sent. The throw belongs to that
  // row alone, so the batch still reaches the next one instead of the whole run rejecting.
  const broken = row('b1', () => ({ bot: {} }))
  const good = row('b2', () => ({ bot: {} }))
  const brokenItem = { ...broken.item, bot: null } as unknown as RosterItem
  const items = [brokenItem, good.item]
  const { run } = started()
  const plan: ApplyPlan = { items, backend: 'claude', model: null, options: {} }
  const reported: Record<string, BatchOutcome> = {}
  const { tally, appliedKeys } = await applyBatch(plan, run, allShown(items), words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, {
    requested: 2,
    applied: 1,
    failed: 1,
    modelMissing: 0,
    catalogUnreadable: 0,
    settingsRejected: 0,
    hostGuard: 0,
    saveError: 1,
  })
  assert.deepEqual(appliedKeys, ['mac/b2'], 'the row after the bad patch is still saved')
  assert.deepEqual(broken.calls, [], 'a row whose patch threw is never sent a write')
  assert.deepEqual(good.calls.map((c) => c.method), ['updateBot'])
  assert.deepEqual(reported['mac/b1']?.ok, false)
})

test('an apply whose computer never woke for a row the filter has since hidden is left alone', async () => {
  let shown = new Set(['mac/b1'])
  const { item, calls } = row('b1', () => ({ bot: {} }), {
    before: async () => {
      // The filter hides the row while its link is still waking, then the wait fails.
      shown = new Set()
      throw new Error('Your computer is offline.')
    },
  })
  const { run } = started()
  const plan: ApplyPlan = { items: [item], backend: 'claude', model: null, options: {} }
  const reported: Record<string, BatchOutcome> = {}
  const { tally, appliedKeys } = await applyBatch(plan, run, () => shown, words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, {
    requested: 1,
    applied: 0,
    failed: 0,
    modelMissing: 0,
    catalogUnreadable: 0,
    settingsRejected: 0,
    hostGuard: 0,
    saveError: 0,
  }, 'a hidden row is not a failure')
  assert.deepEqual(appliedKeys, [])
  assert.deepEqual(reported, {}, 'a hidden row is not drawn')
  assert.deepEqual(calls, [])
})

test('an apply that went stale while the link woke never writes, and its rows are the remainder', async () => {
  const { runs, run } = started()
  const { item, calls } = row('b1', () => ({ bot: {} }), { before: async () => runs.cancel() })
  const plan: ApplyPlan = { items: [item], backend: 'claude', model: null, options: {} }
  const { tally, appliedKeys } = await applyBatch(plan, run, allShown([item]), words, () => {})

  assert.deepEqual(tally, { requested: 1, applied: 0, failed: 0, modelMissing: 0, catalogUnreadable: 0, settingsRejected: 0, hostGuard: 0, saveError: 0 })
  assert.deepEqual(appliedKeys, [])
  assert.deepEqual(calls, [])
})

test('the apply event names the five kinds in the catalog snake_case, and they sum to failed', () => {
  const tally = runTally(5)
  countApplied(tally)
  for (const failure of ['modelMissing', 'catalogUnreadable', 'settingsRejected', 'hostGuard', 'saveError'] as const)
    countFailure(tally, failure)
  const body = tallyBody(tally)

  assert.deepEqual(Object.keys(body).sort(), [
    'applied',
    'catalog_unreadable',
    'failed',
    'host_guard',
    'model_missing',
    'requested',
    'save_error',
    'settings_rejected',
  ])
  assert.equal(body.model_missing + body.catalog_unreadable + body.settings_rejected + body.host_guard + body.save_error, body.failed)
})

test('a bot hidden while its computer was asked, shown again by the save loop, is left for a retry', async () => {
  // Two computers, so each row has a check key of its own. Alpha is hidden for the whole check pass
  // and back for the save loop: nothing was ever asked for it, so it is neither written nor counted
  // as a failed read — it stays checked, the way a row the run never reached does.
  let shown = new Set(['c2/b2'])
  const alpha = row('b1', () => ({ ok: true }), { computer: 'c1' })
  const beta = row('b2', () => {
    shown = new Set(['c1/b1', 'c2/b2'])
    return { ok: true }
  }, { computer: 'c2' })
  const items = [alpha.item, beta.item]
  const { run } = started()
  const plan: ApplyPlan = { items, backend: 'claude', model: 'opus', options: {} }
  const reported: Record<string, BatchOutcome> = {}
  const { tally, appliedKeys } = await applyBatch(plan, run, () => shown, words, (key, outcome) => {
    reported[key] = outcome
  })

  assert.deepEqual(tally, { requested: 2, applied: 1, failed: 0, modelMissing: 0, catalogUnreadable: 0, settingsRejected: 0, hostGuard: 0, saveError: 0 })
  assert.deepEqual(appliedKeys, ['c2/b2'], 'only the bot that was asked is applied')
  assert.deepEqual(alpha.calls, [], 'the bot hidden at check time is never asked or written')
  assert.deepEqual(reported, { 'c2/b2': { ok: true, text: 'Applied' } }, 'the re-shown bot is not drawn as a failed read')
})

test('a changed pick is not waited out: the in-flight catalog read races the run and loses', async () => {
  const { runs, run } = started()
  const { item, calls } = row('b1', () => new Promise(() => {}))
  const plan: ApplyPlan = { items: [item], backend: 'claude', model: 'opus', options: {} }
  const batch = applyBatch(plan, run, allShown([item]), words, () => {})
  // The read is in flight and never answers; a pick change ends the wait without it, so the batch
  // (and the sheet's applying state) is not held for the read's whole patience.
  await new Promise((resolve) => setTimeout(resolve, 20))
  runs.cancel()
  const { tally, appliedKeys } = await batch

  assert.deepEqual(tally, { requested: 1, applied: 0, failed: 0, modelMissing: 0, catalogUnreadable: 0, settingsRejected: 0, hostGuard: 0, saveError: 0 })
  assert.deepEqual(appliedKeys, [])
  assert.equal(calls.filter((c) => c.method === 'updateBot').length, 0, 'a stale run writes nothing')
})
