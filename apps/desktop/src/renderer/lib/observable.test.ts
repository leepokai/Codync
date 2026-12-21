import { test } from 'node:test'
import assert from 'node:assert/strict'
import { Observable } from './observable.ts'

class Counter extends Observable {
  later() {
    this.changed()
  }

  now() {
    this.changed()
    this.changedNow()
  }
}

test('changed() batches to one notification a microtask', async () => {
  const model = new Counter()
  let calls = 0
  model.subscribe(() => calls++)
  model.later()
  model.later()
  assert.equal(calls, 0)
  await Promise.resolve()
  assert.equal(calls, 1)
})

// A render before the notification reads the new values: with the old version React saw nothing new in it and dropped its
// effects, so a thread whose panel was just closed stayed unread.
test('changed() moves the version at once, before it notifies', () => {
  const model = new Counter()
  const before = model.getVersion()
  model.later()
  assert.notEqual(model.getVersion(), before)
})

// A controlled field must re-render inside onChange, or React writes the old value back mid-composition (#761).
test('changedNow() notifies at once, and the pending batch does not notify again', async () => {
  const model = new Counter()
  let calls = 0
  model.subscribe(() => calls++)
  model.now()
  assert.equal(calls, 1)
  await Promise.resolve()
  assert.equal(calls, 1)
})
