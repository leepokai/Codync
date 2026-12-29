import { test } from 'node:test'
import assert from 'node:assert/strict'
import { Observable, shownVersion } from './observable.ts'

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

/** A page to show and hide, in place of `document`. */
function page() {
  const events = new EventTarget()
  const fake = Object.assign(events, { hidden: false })
  Object.defineProperty(globalThis, 'document', { value: fake, configurable: true })
  return (hidden: boolean) => {
    fake.hidden = hidden
    events.dispatchEvent(new Event('visibilitychange'))
  }
}

// A hidden page has no frames, and Chromium keeps what is removed with an animation until the next one: an island that
// went on drawing while the screen was off ran its page out of memory every hour or two.
test('a hidden window holds the version it showed, and reads the newest one once it shows', async () => {
  const hide = page()
  const model = new Counter()
  const shown = shownVersion(model)
  let calls = 0
  const stop = shown.subscribe(() => calls++)
  model.later()
  const seen = shown.getVersion()
  assert.equal(seen, model.getVersion())
  hide(true)
  model.later()
  model.later()
  assert.equal(shown.getVersion(), seen)
  await Promise.resolve()
  calls = 0
  hide(false)
  assert.equal(calls, 1)
  assert.equal(shown.getVersion(), model.getVersion())
  stop()
  hide(true)
  assert.equal(calls, 1)
})
