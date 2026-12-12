import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  nextSheetGeneration,
  parseLocal,
  savedTime,
  scheduleClick,
  scheduleCloseFocus,
  scheduleCommandError,
  scheduleFinalFocus,
  schedulePasted,
  scheduleRowConflict,
  scheduleTimeError,
  sheetAfter,
  sheetDialogTitle,
  sheetDismiss,
  sheetEscapeAction,
  sheetInputsLocked,
  sheetNonce,
  sheetStaysMounted,
} from './schedule-sheet.ts'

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

test('a clock click opens a fresh sheet, and the dialog keeps its name', () => {
  assert.equal(nextSheetGeneration(true, false, null, null, 0), 1, 'the first open starts a form and a nonce')
  assert.equal(nextSheetGeneration(true, true, null, null, 1), 1, 'typing in the open sheet does not reset it')
  assert.equal(nextSheetGeneration(false, true, null, null, 1), 1, 'closing keeps the draft through the exit transition')
  assert.equal(nextSheetGeneration(true, false, null, null, 1), 2, 'the next open starts again')
  assert.equal(nextSheetGeneration(true, true, 'row-2', 'row-1', 2), 3, 'a different message starts again too')
  assert.equal(sheetDialogTitle(false), 'Schedule send…')
  assert.equal(sheetDialogTitle(true), 'Edit schedule')
})

test('the sheet stays mounted across close so its exit transition can run', () => {
  assert.equal(sheetStaysMounted(true, false), true, 'open')
  assert.equal(sheetStaysMounted(false, true), true, 'closed, still in the tree')
  assert.equal(sheetStaysMounted(false, false), false, 'never opened')
})

test('escape refuses while busy, and a nested refusal dialog takes escape instead', () => {
  assert.equal(sheetEscapeAction(true, false), 'refuse', 'the host still has the action')
  assert.equal(sheetEscapeAction(false, true), 'close-refusal', 'the refusal dialog is the layer escape closes')
  assert.equal(sheetEscapeAction(true, true), 'close-refusal', 'the refusal dialog stays in front of a busy sheet')
  assert.equal(sheetEscapeAction(false, false), 'close-sheet', 'an idle sheet closes')
})

test('focus returns to the composer field after a landed schedule, and to the opener otherwise', () => {
  assert.equal(scheduleCloseFocus(true, true), 'field')
  assert.equal(scheduleCloseFocus(true, false), 'opener', 'a tray edit has no composer field to take')
  assert.equal(scheduleCloseFocus(false, true), 'opener', 'cancel and escape return to the clock')
})

test('cancel returns the opener button, not null', () => {
  const field = { isConnected: true } as HTMLElement
  const opener = { isConnected: true } as HTMLElement
  assert.equal(scheduleFinalFocus(false, field, opener), opener, 'cancel and escape return to the clock')
  assert.equal(scheduleFinalFocus(true, field, opener), field)
  assert.equal(scheduleFinalFocus(true, null, opener), opener, 'a tray edit has no composer field')
  assert.equal(scheduleFinalFocus(false, field, { isConnected: false } as HTMLElement), null)
  assert.equal(scheduleFinalFocus(false, field, null), null)
})

test('a picker value is epoch milliseconds in this zone, and an incomplete one is not a time', () => {
  assert.equal(parseLocal(''), null)
  assert.equal(parseLocal('2026-06-15'), null)
  assert.equal(parseLocal('2026-06-15T14'), null)
  assert.equal(parseLocal('2026-06-15T14:30'), new Date(2026, 5, 15, 14, 30, 0, 0).getTime())
  assert.equal(parseLocal('2026-13-40T99:99'), null)
})

test('a minute the clocks skip is not a time the sheet will save', () => {
  const zone = process.env.TZ
  try {
    // A zone that moves its clocks forward loses an hour on its spring day, so `new Date` reads 02:30 back as
    // 03:30. Saving that would deliver an hour after the minute the sheet shows; the sheet asks for another time.
    process.env.TZ = 'America/New_York'
    assert.equal(new Date('2027-03-14T02:30').getHours(), 3, 'this runtime honors TZ')
    assert.equal(parseLocal('2027-03-14T02:30'), null, 'the skipped minute is refused')
    assert.equal(parseLocal('2027-03-14T01:30'), new Date(2027, 2, 14, 1, 30).getTime(), 'the minute before is a time')
    assert.equal(parseLocal('2027-03-14T03:30'), new Date(2027, 2, 14, 3, 30).getTime(), 'the minute after is a time')
  } finally {
    if (zone === undefined) delete process.env.TZ
    else process.env.TZ = zone
  }
})

test('a save keeps a held message’s own instant unless the user moves the picker', () => {
  const stored = new Date(2026, 5, 15, 14, 30, 50, 321).getTime()
  const picked = '2026-06-15T14:30'
  assert.equal(savedTime(picked, stored), stored, 'the original picker minute keeps the exact instant')
  assert.equal(
    savedTime('2026-06-15T14:32', stored),
    new Date(2026, 5, 15, 14, 32).getTime(),
    'moving the picker takes the minute it names',
  )
  assert.equal(
    savedTime('2026-06-16T09:00'),
    new Date(2026, 5, 16, 9, 0, 0, 0).getTime(),
    'a new schedule has no earlier instant to keep',
  )
  assert.equal(savedTime('', stored), null, 'an incomplete pick is not a time, even over a held one')
})

test('only new or changed fire times need 30 seconds of lead time', () => {
  const now = new Date(2026, 5, 15, 14, 29, 45).getTime()
  const original = now + 21_321
  const later = now + 600_000
  const tooSoon = savedTime('2026-06-15T14:30', later)
  assert.equal(scheduleTimeError(original, original, now), null, 'a pending message can still change its text')
  assert.equal(scheduleTimeError(original, original, original), 'Pick a time at least 30 seconds out', 'already due')
  assert.equal(scheduleTimeError(original, original, original + 1), 'Pick a time at least 30 seconds out', 'past due')
  assert.equal(scheduleTimeError(null, original, now), 'Pick a time')
  assert.equal(scheduleTimeError(tooSoon, later, now), 'Pick a time at least 30 seconds out', 'a different minute only 15 seconds away')
  assert.equal(scheduleTimeError(now + 30_000, undefined, now), 'Pick a time at least 30 seconds out', 'the host refuses the boundary')
  assert.equal(scheduleTimeError(now + 30_001, undefined, now), null)
  assert.equal(scheduleTimeError(savedTime('2026-06-15T14:31', original), original, now), null, 'a valid reschedule')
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

test('a bare /new cannot be scheduled', () => {
  // /new starts a fresh session when it is sent now; a time would only deliver the words to the agent.
  const command = (kind: string) => ({ name: 'x', title: 'x', icon: 'x', detail: '', action: { kind } })
  assert.match(scheduleCommandError(command('new')) ?? '', /\/new/)
  assert.equal(scheduleCommandError(command('side')), null, '/side still schedules')
  assert.equal(scheduleCommandError(command('plan')), null, '/plan still schedules')
  assert.equal(scheduleCommandError(command('skill')), null, 'a skill is ordinary text')
  assert.equal(scheduleCommandError(null), null, 'ordinary text schedules')
})

test('a schedule carries the pasted blocks a recalled message brought, and Cancel does not spend them', () => {
  // The order is what the host receives: the recalled message's blocks first, then what was pasted in the box.
  assert.deepEqual(schedulePasted(['RECALLED'], []), ['RECALLED'])
  assert.deepEqual(schedulePasted([], ['TYPED']), ['TYPED'])
  assert.deepEqual(schedulePasted(['RECALLED'], ['TYPED']), ['RECALLED', 'TYPED'])
  // A peek, not a take: the same call leaves the recalled list as it was for a later send.
  const recalled = ['RECALLED']
  schedulePasted(recalled, [])
  assert.deepEqual(recalled, ['RECALLED'])
})
