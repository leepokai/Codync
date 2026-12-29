import assert from 'node:assert/strict'
import { test } from 'node:test'
import { afterPageGone, pageRecovery, windowOf } from './renderer-recovery.ts'
import type { CrashedPage, WindowRecoveryOutcome } from './analytics.ts'

test('a page ended on purpose stays gone without counting as a failure', () => {
  assert.equal(afterPageGone('clean-exit', undefined, 0), null)
  assert.equal(afterPageGone('killed', undefined, 0), null)
})

test('a crashed page reloads twice in a row, then stays down', () => {
  for (const reason of ['crashed', 'oom', 'abnormal-exit', 'memory-eviction']) {
    const first = afterPageGone(reason, undefined, 1000)
    assert.deepEqual(first, { at: 1000, count: 1 })
    const second = afterPageGone(reason, { at: 1000, count: 1 }, 2000)
    assert.deepEqual(second, { at: 2000, count: 2 })
    assert.equal(afterPageGone(reason, { at: 2000, count: 2 }, 3000), 'stay_down')
  }
})

test('a page that stayed up a minute starts the count again', () => {
  assert.equal(afterPageGone('crashed', { at: 0, count: 2 }, 59_999), 'stay_down')
  assert.deepEqual(afterPageGone('crashed', { at: 0, count: 2 }, 60_000), { at: 60_000, count: 1 })
})

const ISLAND: CrashedPage = { window: 'island', minutes_up: 75, memory_mb: 3900, away: true }

/** A recovery with a fake page: what it reported, how often it reloaded, and who waits for the page to load. */
function recovering() {
  const reports: WindowRecoveryOutcome[] = []
  const crashes: CrashedPage[] = []
  const page = {
    reloads: 0,
    waiting: [] as (() => void)[],
    reload() { this.reloads++ },
    once(_event: 'did-finish-load', listener: () => void) { this.waiting.push(listener) },
  }
  const recover = pageRecovery((outcome, crashed) => {
    reports.push(outcome)
    crashes.push(crashed)
  })
  return { reports, crashes, page, gone: (reason: string, crashed = ISLAND) => recover(page, reason, crashed) }
}

test('a recovery reports once, when its page has loaded, however often the reload crashed', () => {
  const { reports, page, gone } = recovering()
  gone('crashed')
  gone('crashed')
  assert.equal(page.reloads, 2)
  assert.deepEqual(reports, [])
  assert.equal(page.waiting.length, 1)
  page.waiting[0]!()
  assert.deepEqual(reports, ['reloaded'])
})

test('a recovery says what the page was like when it first went, not after its reload', () => {
  const { crashes, page, gone } = recovering()
  gone('oom')
  gone('oom', { window: 'island', minutes_up: 0, away: true })
  page.waiting[0]!()
  assert.deepEqual(crashes, [ISLAND])
})

test('a crashed page is named by the window its address is for', () => {
  assert.equal(windowOf('app://codync/index.html?window=island'), 'island')
  assert.equal(windowOf('http://localhost:5173/?window=chat&bot=1'), 'chat')
  assert.equal(windowOf('app://codync/index.html?window=pairing'), 'pairing')
  assert.equal(windowOf('app://codync/index.html'), 'other')
  assert.equal(windowOf(''), 'other')
})

test('a page that keeps crashing stays down and says so', () => {
  const { reports, page, gone } = recovering()
  for (let crash = 0; crash < 3; crash++) gone('crashed')
  assert.equal(page.reloads, 2)
  assert.deepEqual(reports, ['gave_up'])
})

test('a page ended on purpose is neither reloaded nor reported', () => {
  const { reports, page, gone } = recovering()
  gone('clean-exit')
  assert.equal(page.reloads, 0)
  assert.deepEqual(reports, [])
})
