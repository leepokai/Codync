import assert from 'node:assert/strict'
import { test } from 'node:test'
import { billedLine, cacheLine, cacheTtlOf, normalizeSessionContext, normalizeUsageInsight, occupancyOf, turnUsageOf } from './context-insight.ts'
import { normalizeBot } from './models.ts'

test('a bot carries the slim head from the host', () => {
  const bot = normalizeBot({
    id: 'b',
    context: { used: 176000, size: 200000 },
    lastTurn: { at: 1, inputTokens: 10, cachedReadTokens: 80, cachedWriteTokens: 10, outputTokens: 4, cache: 'read', hitRate: 0.8 },
    cacheTtl: { warmFor: 5, coldAfter: 60, source: 'claude' },
  })
  assert.deepEqual(bot.context, { used: 176000, size: 200000 })
  assert.equal(bot.lastTurn?.cache, 'read')
  assert.equal(bot.lastTurn?.hitRate, 0.8)
  assert.equal(bot.cacheTtl?.warmFor, 5)
})

test('a host older than the head sends none', () => {
  const bot = normalizeBot({ id: 'b' })
  assert.equal(bot.context, null)
  assert.equal(bot.lastTurn, null)
  assert.equal(bot.cacheTtl, null)
})

test('a Context sheet decodes the detail the host folds', () => {
  const insight = normalizeSessionContext({
    occupancy: { used: 10, size: 100 },
    lastTurn: { cache: 'cold' },
    sessionHitRate: 0.5,
    ttl: { warmFor: null, coldAfter: null, source: null },
    compactions: 2,
    snapshotBytes: 40,
    rebasePending: true,
    cache: 'cold',
    series: [{ at: 1, used: 10, size: 100 }],
    events: [{ at: 2, kind: 'compaction', usedBefore: 80, sizeBefore: 100, usedAfter: 10, sizeAfter: 100 }],
    files: [{ path: 'a.rs', read: 1, written: 0, searched: 0, added: 0, removed: 0, incomplete: false }],
    commands: [{ title: 'ls', status: 'completed', command: 'ls', durationMs: 12, incomplete: false, at: 3 }],
    family: [{ id: 'b', kind: 'chat', name: 'Ada', context: { used: 10, size: 100 } }],
  })
  assert.equal(insight.occupancy?.used, 10)
  assert.equal(cacheLine(insight.lastTurn?.cache), 'Cache cold')
  assert.equal(insight.series.length, 1)
  assert.equal(insight.events[0]?.kind, 'compaction')
  assert.equal(insight.files[0]?.path, 'a.rs')
  assert.equal(insight.commands[0]?.durationMs, 12)
  assert.equal(insight.family[0]?.name, 'Ada')
  assert.equal(insight.rebasePending, true)
})

test('usage totals decode a day without billed input', () => {
  const insight = normalizeUsageInsight({
    days: 7, turns: 2, knownTurns: 2, cachedReadTokens: 80, cachedWriteTokens: 10, inputTokens: 10,
    outputTokens: 4, billedInput: 100, hitRate: 0.8,
    byDay: [{ day: 1, turns: 2, cachedReadTokens: 80, cachedWriteTokens: 10, inputTokens: 10, outputTokens: 4 }],
  })
  assert.equal(insight.hitRate, 0.8)
  assert.equal(insight.byDay[0]?.billedInput, 100)
  assert.equal(billedLine(insight), '100')
})

test('occupancy, last turn and TTL that do not read are left out', () => {
  assert.equal(occupancyOf({ used: 1, size: 0 }), null)
  assert.equal(turnUsageOf(null), null)
  assert.equal(cacheTtlOf(undefined), null)
})
