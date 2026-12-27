import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { BrowserInput } from '@shared/models'
import { placeIn, pressed, queued } from './browser-input.ts'

const key = (key: string, held: object = {}) => pressed({ key, shiftKey: false, metaKey: false, ctrlKey: false, ...held })

test('a key that types is left to its text, and shortcuts of the app stay with it', () => {
  assert.deepEqual(key('Enter'), { type: 'key', key: 'Enter' })
  assert.deepEqual(key('Tab', { shiftKey: true }), { type: 'key', key: 'Tab', shift: true })
  assert.deepEqual(key('a', { metaKey: true }), { type: 'selectAll' })
  for (const none of [key('a'), key('v', { metaKey: true }), key('Enter', { isComposing: true }), key('Shift')]) assert.equal(none, null)
})

test('a point is a place in the picture, not in the bars beside it', () => {
  const box = { left: 100, top: 0, width: 400, height: 200 }
  assert.deepEqual(placeIn(300, 100, box, { width: 1000, height: 1000 }), { x: 0.5, y: 0.5 })
  assert.equal(placeIn(150, 100, box, { width: 1000, height: 1000 }), null)
})

test('what waits to be sent keeps its order, with the moves between left out', () => {
  const pointer = (phase: 'down' | 'move' | 'drag', x: number): BrowserInput => ({ type: 'pointer', phase, x, y: 0 })
  const all = [pointer('move', 0.1), pointer('move', 0.2), pointer('down', 0.2), pointer('drag', 0.3), pointer('drag', 0.4)]
  assert.deepEqual(all.reduce(queued, []), [all[1], all[2], all[4]])
  const wheel = (dy: number): BrowserInput => ({ type: 'scroll', x: 0, y: 0, dx: 0, dy })
  assert.deepEqual([wheel(3), wheel(4)].reduce(queued, []), [wheel(7)])
})
