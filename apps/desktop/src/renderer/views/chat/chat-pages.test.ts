import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '@shared/models'
import { buildChat } from './chat-items.ts'
import { rowIndex, startOf } from './chat-pages.ts'

const MINUTE = 60_000
const said = (i: number, apart: number) =>
  ({ id: `e${i}`, seq: i, kind: 'user', createdAt: i * apart, data: { text: `message ${i}` } }) as unknown as Entry
const chat = (from: number, to: number, apart: number) => buildChat(Array.from({ length: to - from }, (_, i) => said(from + i, apart)))

test('an older page sent close together keeps the rows starting where the reader was', () => {
  const newest = chat(200, 300, 2 * MINUTE)
  const first = newest[0]!.id
  const all = chat(0, 300, 2 * MINUTE)
  assert.equal(all[startOf(all, first)]!.id, 'e200')
})

test('an older page an hour or more before keeps its separator as the first row', () => {
  const newest = chat(200, 300, 90 * MINUTE)
  const first = newest[0]!.id
  const all = chat(0, 300, 90 * MINUTE)
  assert.equal(all[startOf(all, first)]!.id, first)
})

test('an older page that joins the first row of the loaded ones keeps the reader at it', () => {
  const talk = (i: number) => ({ kind: 'notice', data: { conversation: { id: 'talk', message: `m${i}`, name: 'Bo', status: 'completed' } } })
  const approval = () => ({ kind: 'permission', data: { status: 'answered', selected: 'yes', options: [{ optionId: 'yes', kind: 'allow_once', name: 'Allow' }] } })
  const routine = (i: number) => ({ kind: 'notice', data: { text: 'Routine · Check in', routineId: 'c', runId: `r${i}` } })
  for (const [kind, joining] of [['conversation', talk], ['requests', approval], ['routineRuns', routine]] as const) {
    // 90 to 109 are one line, which the loaded rows begin in the middle of.
    const entries = Array.from({ length: 200 }, (_, i) => ({ ...said(i, 2 * MINUTE), ...(i >= 90 && i < 110 ? joining(i) : {}) }) as Entry)
    const [separator, line] = buildChat(entries.slice(100))
    assert.deepEqual([separator!.kind, line!.kind], ['separator', kind])
    const all = buildChat(entries)
    for (const first of [separator!, line!]) {
      const at = all[startOf(all, first.id)]!
      assert.deepEqual([at.kind, at.id], [kind, 'e90'])
    }
  }
})

test("the separator that led the loaded rows finds its row after an older page took it away", () => {
  const first = chat(200, 300, 2 * MINUTE)[0]!.id
  const all = chat(0, 300, 2 * MINUTE)
  assert.equal(all[rowIndex(all, first)]!.id, 'e200')
})
