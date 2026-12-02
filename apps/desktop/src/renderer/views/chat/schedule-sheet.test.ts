import assert from 'node:assert/strict'
import { test } from 'node:test'
import { scheduleClick, scheduleRowConflict, sheetAfter, sheetDismiss, sheetInputsLocked, sheetNonce } from './schedule-sheet.ts'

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

test('a differing scheduled row names itself for the next submit', () => {
  assert.deepEqual(
    scheduleRowConflict(
      { text: 'original words', notBefore: 9_999_999_999_999, pasted: [] },
      { rev: 2, data: { status: 'scheduled', text: 'newer words', notBefore: 9_999_999_999_999 } },
    ),
    { notice: 'Already scheduled with different words', baseRev: 2 },
  )
})

test('the same words, time and pasted blocks are not a conflict', () => {
  assert.deepEqual(
    scheduleRowConflict(
      { text: '  later  ', notBefore: 9_999_999_999_999, pasted: ['quoted line', '   '] },
      { rev: 3, data: { status: 'scheduled', text: 'later', notBefore: 9_999_999_999_999, pasted: ['quoted line'] } },
    ),
    { notice: null, baseRev: undefined },
  )
})

test('a sent or cancelled row does not bind a base revision', () => {
  for (const status of ['sent', 'cancelled']) {
    assert.deepEqual(
      scheduleRowConflict(
        { text: 'original words', notBefore: 9_999_999_999_999, pasted: [] },
        { rev: 4, data: { status, text: 'newer words', notBefore: 9_999_999_999_999 } },
      ),
      { notice: null, baseRev: undefined },
    )
  }
  assert.equal(sheetAfter({ pending: false, accepted: false }), 'stay', 'the sheet stays open on the returned row')
})

test('text and time rest while the host has the schedule', () => {
  assert.equal(sheetInputsLocked({ pending: true, accepted: null }), true, 'with the host: the draft rests')
  assert.equal(sheetInputsLocked({ pending: true, accepted: false }), true, 'an answer never lands while one is out')
  assert.equal(sheetInputsLocked({ pending: false, accepted: null }), false, 'nothing sent yet: the draft is editable')
  assert.equal(sheetInputsLocked({ pending: false, accepted: false }), false, 'a refused save keeps the draft editable')
  assert.equal(sheetInputsLocked({ pending: false, accepted: true }), false, 'an accepted save is closing, not still editing')
})

test('a clock click during dictation finishes before the sheet opens', () => {
  const order: string[] = []
  let pending: (() => void) | null = null
  scheduleClick(
    true,
    true,
    (done) => {
      order.push('finish')
      pending = done
    },
    () => order.push('after'),
    () => order.push('open'),
  )
  assert.deepEqual(order, ['finish'], 'the sheet must not open while the last words are still on their way')
  assert.equal(typeof pending, 'function')
  pending!()
  // `after` is the opener the caller deferred by one render. The immediate open must not run.
  assert.deepEqual(order, ['finish', 'after'])
})

test('a clock click with dictation idle opens without finishing', () => {
  const order: string[] = []
  scheduleClick(false, true, () => order.push('finish'), () => order.push('after'), () => order.push('open'))
  assert.deepEqual(order, ['open'])
})

test('an empty draft or an attachment neither opens the sheet nor stops dictation', () => {
  const order: string[] = []
  const finish = () => order.push('finish')
  const after = () => order.push('after')
  const open = () => order.push('open')
  scheduleClick(true, false, finish, after, open)
  scheduleClick(false, false, finish, after, open)
  assert.deepEqual(order, [])
})
