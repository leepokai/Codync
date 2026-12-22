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

test("the separator that led the loaded rows finds its row after an older page took it away", () => {
  const first = chat(200, 300, 2 * MINUTE)[0]!.id
  const all = chat(0, 300, 2 * MINUTE)
  assert.equal(all[rowIndex(all, first)]!.id, 'e200')
})
