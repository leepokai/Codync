import { test } from 'node:test'
import assert from 'node:assert/strict'
import { canRecallStopped, stopNotice } from './recall.ts'
import type { Entry, EntryData } from './models.ts'

const entry = (seq: number, kind: string, data: EntryData = {}): Entry =>
  ({ id: `e${seq}`, seq, botId: 'b', rev: seq, kind, turn: seq, data, createdAt: 0, updatedAt: 0 })

test('a chat whose newest entry is a Stop notice was just stopped', () => {
  const stopped = entry(5, 'notice', { stopReason: 'cancelled' })
  // A message the Stop dropped from the queue sorts later by turn, but came first.
  const dropped = { ...entry(4, 'user', { text: 'next', status: 'cancelled' }), turn: 9 }
  assert.equal(stopNotice([entry(1, 'user'), entry(2, 'agent'), dropped, stopped]), stopped)
})

test('anything after the Stop, or another ending, means nothing comes back', () => {
  assert.equal(stopNotice([entry(5, 'notice', { stopReason: 'cancelled' }), entry(6, 'user', { text: 'again' })]), undefined)
  assert.equal(stopNotice([entry(1, 'user'), entry(2, 'agent')]), undefined, 'an answered message never comes back')
  assert.equal(stopNotice([entry(1, 'user'), entry(2, 'notice', { stopReason: 'max_tokens' })]), undefined)
  assert.equal(stopNotice([]), undefined)
})

test('an older host brings nothing back', () => {
  assert.equal(canRecallStopped('2.62.1'), false)
  assert.equal(canRecallStopped('2.63.0'), true)
  assert.equal(canRecallStopped(undefined), false)
})
