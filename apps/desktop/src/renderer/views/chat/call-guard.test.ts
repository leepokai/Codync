import assert from 'node:assert/strict'
import { test } from 'node:test'
import { CALL_QUIET_MS, CallGuard, type ComposerButton } from './call-guard.ts'

/** A guard on a clock the test moves; `press` is one tap on Call: whether it started a call. */
function guarded(...shown: ComposerButton[]) {
  let clock = 0
  const ignored: ComposerButton[] = []
  const guard = new CallGuard((replaced) => ignored.push(replaced), () => clock)
  for (const button of shown) guard.shows(button)
  return {
    guard,
    ignored,
    wait: (ms: number) => { clock += ms },
    press: () => {
      guard.pressBegan()
      const starts = guard.startsCall()
      guard.pressEnded()
      return starts
    },
  }
}

test('a press just after Stop became Call starts no call, and one after the quiet time does', () => {
  const { press, wait, ignored } = guarded('stop', 'call')
  wait(CALL_QUIET_MS - 1)
  assert.equal(press(), false)
  wait(CALL_QUIET_MS)
  assert.equal(press(), true)
  assert.deepEqual(ignored, ['stop'])
})

test('a press that began on Stop never starts a call, however long it is held', () => {
  const { guard, wait, ignored } = guarded('stop')
  guard.pressBegan()
  guard.shows('call')
  wait(60_000)
  assert.equal(guard.startsCall(), false)
  assert.deepEqual(ignored, ['stop'])
})

test('taps in a row on Stop start no call when the reply ends between them', () => {
  const { press, wait } = guarded('stop', 'call')
  for (let tap = 0; tap < 5; tap++) {
    wait(CALL_QUIET_MS * 0.6)
    assert.equal(press(), false, `tap ${tap + 1}`)
  }
})

test('a box that opens with Call, or has shown it a while, calls at once', () => {
  assert.equal(guarded('call').press(), true)
  const { guard, press, wait } = guarded('stop', 'call')
  wait(CALL_QUIET_MS)
  // The box draws again with the same button.
  guard.shows('call')
  assert.equal(press(), true)
})

test('the second tap of a double tap on Send, and one on Interrupt as the call ends, start no call', () => {
  for (const button of ['send', 'interrupt'] as const) {
    const { press, ignored } = guarded(button, 'call')
    assert.equal(press(), false)
    assert.deepEqual(ignored, [button])
  }
})

test('a press without a beginning, as a screen reader makes, counts from when it acts', () => {
  const { guard, wait } = guarded('stop', 'call')
  assert.equal(guard.startsCall(), false)
  wait(CALL_QUIET_MS)
  assert.equal(guard.startsCall(), true)
})

test('a press on Stop that was let go elsewhere leaves nothing behind', () => {
  const { guard, wait } = guarded('stop')
  guard.pressBegan()
  guard.pressEnded()
  guard.shows('call')
  wait(CALL_QUIET_MS)
  assert.equal(guard.startsCall(), true)
})
