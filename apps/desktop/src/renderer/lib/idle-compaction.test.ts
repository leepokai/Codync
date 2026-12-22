import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { IdleAdvice } from '../../shared/models.ts'
import { idleRows, idleSizeText, idleTimeText, minutesLabel, parseTypedMinutes, type IdleChoice, type IdleChoicePatch } from './idle-compaction.ts'

const GONE = 'The cache is gone by then, so the summary costs more.'
const MAYBE = 'The cache may be gone by then, so the summary may cost more.'
const SMALL = 'Below 100K, a summary costs more than it saves.'
const sizes = { min: 50_000, max: 960_000, step: 10_000, presets: [50_000, 100_000, 200_000] }

/** Codex's: sure for half an hour, surely gone after a day. */
const advice: IdleAdvice = {
  time: { text: '25 minutes', reason: 'GPT keeps its cache for at least 30 minutes.', past: [{ minutes: 31, note: MAYBE }, { minutes: 1440, note: GONE }] },
  size: { tokens: 100_000, reason: 'From this size on, a summary costs less than reading the chat again.', under: { tokens: 100_000, note: SMALL } },
  minutes: { min: 5, max: 1440, presets: [30, 60, 120] },
}
const same = (text: string) => text
const choice = (over: Partial<IdleChoice> = {}): IdleChoice => ({ after: null, size: null, advice, set: () => {}, ...over })
const submenus = (c: IdleChoice, window: typeof sizes | null = sizes) => idleRows(c, window, () => {}, same).map((row) => row.submenu ?? [])

test('a time reads in hours only when it is whole ones', () => {
  assert.deepEqual([1, 25, 60, 90, 120, 1440].map((m) => minutesLabel(m, same)), ['1 minute', '25 minutes', '1 hour', '90 minutes', '2 hours', '24 hours'])
  assert.equal(minutesLabel(120, (t) => (t === '{count} hours' ? '{count} 小時' : t)), '2 小時')
})

test('a typed time is held to what the host takes', () => {
  assert.deepEqual(['45', ' 45.4 ', '1', '9999', '0', '-5', 'an hour', ''].map((t) => parseTypedMinutes(t, advice.minutes)), [45, 45, 5, 1440, null, null, null, null])
})

test('the recommended ones say their number, and why', () => {
  assert.deepEqual([idleTimeText(choice(), same), idleSizeText(choice(), same)], ['Recommended · 25 minutes', 'Recommended · 100K'])
  const [time, size] = submenus(choice())
  assert.deepEqual([time[0], size[0]].map((m) => [m.title, m.detail, m.selected]), [
    ['Recommended · 25 minutes', advice.time.reason, true], ['Recommended · 100K', advice.size.reason, true],
  ])
  const unknown = choice({ advice: { ...advice, size: { ...advice.size, tokens: null } } })
  assert.equal(idleSizeText(unknown, same), 'Recommended', 'while the size it follows waits for the window')
})

test("the user's own ones say what they cost, the last cost a time reaches", () => {
  const time = (after: number) => idleTimeText(choice({ after }), same)
  assert.deepEqual([30, 31, 1439, 1440].map(time), ['30 minutes', `31 minutes · ${MAYBE}`, `1439 minutes · ${MAYBE}`, `24 hours · ${GONE}`])
  assert.deepEqual([90_000, 100_000].map((size) => idleSizeText(choice({ size }), same)), [`90K · ${SMALL}`, '100K'])
})

test('what a listed one costs is said before it is picked', () => {
  const [time, size] = submenus(choice({ after: 60 }))
  assert.deepEqual(time.map((m) => [m.title, m.heading, m.divider ?? false, m.selected]), [
    ['Recommended · 25 minutes', undefined, false, false],
    ['30 minutes', undefined, true, false],
    ['1 hour', MAYBE, true, true], ['2 hours', undefined, false, false],
    ['Custom time…', undefined, true, false],
  ])
  assert.deepEqual(size.map((m) => [m.title, m.detail, m.divider ?? false]), [
    ['Recommended · 100K', advice.size.reason, false],
    ['50K', SMALL, true], ['100K', undefined, false], ['200K', undefined, false],
    ['Custom size…', undefined, true],
  ])
})

test('a time or size that is not listed is a custom one', () => {
  const [time, size] = submenus(choice({ after: 45, size: 130_000 }))
  assert.deepEqual([time, size].map((rows) => rows.filter((m) => m.selected).map((m) => m.title)), [['Custom time…'], ['Custom size…']])
})

test('the recommended one is picked by sending null', () => {
  const sent: IdleChoicePatch[] = []
  submenus(choice({ after: 45, size: 130_000, set: (patch) => sent.push(patch) })).forEach((rows) => rows[0].action?.())
  assert.deepEqual(sent, [{ idleCompactionAfter: null }, { idleCompactionSize: null }])
})

test('sizes wait for the window, times do not', () => {
  const [time, size] = submenus(choice(), null)
  assert.equal(time.length, 5)
  assert.deepEqual(size.slice(1).map((m) => [m.title, m.disabled]), [["Sizes show after the bot's next reply", true]])
})
