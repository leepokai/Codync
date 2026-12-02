import assert from 'node:assert/strict'
import { test } from 'node:test'
import { sheetAfter, sheetDismiss, sheetInputsLocked, sheetNonce } from './schedule-sheet.ts'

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

test('one Schedule send keeps one nonce across retries', () => {
  let mints = 0
  let nonce: string | null = null
  const mint = () => `nonce-${++mints}`
  const press = () => {
    nonce = sheetNonce(nonce, mint)
    return nonce
  }
  assert.equal(press(), 'nonce-1', 'the first press mints the attempt')
  assert.equal(press(), 'nonce-1', 'a second press, before the sheet renders busy or after a dropped link, is the same attempt')
  assert.equal(mints, 1, 'a retry does not schedule a second message')
})

test('text and time rest while the host has the schedule', () => {
  assert.equal(sheetInputsLocked({ pending: true, accepted: null }), true, 'with the host: the draft rests')
  assert.equal(sheetInputsLocked({ pending: true, accepted: false }), true, 'an answer never lands while one is out')
  assert.equal(sheetInputsLocked({ pending: false, accepted: null }), false, 'nothing sent yet: the draft is editable')
  assert.equal(sheetInputsLocked({ pending: false, accepted: false }), false, 'a refused save keeps the draft editable')
  assert.equal(sheetInputsLocked({ pending: false, accepted: true }), false, 'an accepted save is closing, not still editing')
})
