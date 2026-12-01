import assert from 'node:assert/strict'
import { test } from 'node:test'
import { sheetAfter, sheetDismiss } from './schedule-sheet.ts'

test('a schedule sheet closes only once the host accepted the action', () => {
  assert.equal(sheetAfter({ pending: true, accepted: null }), 'busy', 'with the host: the buttons rest')
  assert.equal(sheetAfter({ pending: true, accepted: false }), 'busy', 'an answer never lands while one is out')
  assert.equal(sheetAfter({ pending: false, accepted: true }), 'close', 'the host took the words')
  assert.equal(sheetAfter({ pending: false, accepted: false }), 'stay', 'a refused stale save keeps the draft')
  assert.equal(sheetAfter({ pending: false, accepted: null }), 'stay', 'nothing sent yet: the sheet is open')
})

test('escape leaves a busy schedule sheet alone', () => {
  assert.equal(sheetDismiss(true), false, 'the host still has the action')
  assert.equal(sheetDismiss(false), true, 'an idle sheet can close')
})
