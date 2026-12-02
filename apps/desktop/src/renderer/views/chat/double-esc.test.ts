import assert from 'node:assert/strict'
import { test } from 'node:test'
import { DOUBLE_ESC_MS, escPresses } from './double-esc.ts'

test('two presses of Esc close together interrupt; one, or two far apart, do not', () => {
  const press = escPresses()
  assert.equal(press(0), false)
  assert.equal(press(DOUBLE_ESC_MS + 1), false)
  assert.equal(press(DOUBLE_ESC_MS + 200), true)
  // The pair is used up: the next press starts over.
  assert.equal(press(DOUBLE_ESC_MS + 300), false)
})
