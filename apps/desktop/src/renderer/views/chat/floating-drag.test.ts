import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { closesSideAskOnKey, startsWindowDrag, startsWindowGesture } from './floating-drag.ts'

/** A press target whose `closest` answers for the selectors below it. */
const inside = (tag: string) => ({ closest: (selector: string) => (selector.includes(tag) ? { tag } : null) })
const plain = { closest: () => null }

test('a press on the close button or a field never starts moving the window', () => {
  assert.equal(startsWindowDrag(inside('button')), false)
  assert.equal(startsWindowDrag(inside('input')), false)
  assert.equal(startsWindowDrag(inside('textarea')), false)
  assert.equal(startsWindowDrag(inside('[data-no-drag]')), false)
  // The bar itself, its title and its badge still drag.
  assert.equal(startsWindowDrag(plain), true)
  // A press without an element (a synthetic event) does not drag either.
  assert.equal(startsWindowDrag(null), true)
})

test('pointer resize begins on the resize handle while move still ignores the close button', () => {
  assert.equal(startsWindowGesture('resize', plain), true)
  assert.equal(startsWindowGesture('resize', inside('[data-no-drag]')), true)
  assert.equal(startsWindowGesture('move', inside('button')), false)
  assert.equal(startsWindowGesture('move', plain), true)

  const source = readFileSync(new URL('./FloatingSideAskWindow.tsx', import.meta.url), 'utf8')
  const resizeBlock = source.slice(source.indexOf('floating-side-ask-resize'))
  assert.doesNotMatch(resizeBlock, /data-no-drag/)
  assert.match(source, /startsWindowGesture\(kind,\s*event\.target\)/)
})

test('Escape closes the side question, unless an input method is composing', () => {
  assert.equal(closesSideAskOnKey('Escape', false), true)
  assert.equal(closesSideAskOnKey('Escape', true), false)
  assert.equal(closesSideAskOnKey('Enter', false), false)
})
