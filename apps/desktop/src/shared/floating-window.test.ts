import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clampGeometry, defaultGeometry, FLOAT_MIN_HEIGHT, FLOAT_MIN_WIDTH, moveGeometry, resizeGeometry } from './floating-window.ts'

const viewport = { width: 900, height: 600 }
const EDGE = 12

test('a dragged floating window stays inside the visible viewport', () => {
  const box = defaultGeometry(viewport)
  const far = clampGeometry(moveGeometry(box, { x: 0, y: 0 }, { x: 10_000, y: 10_000 }), viewport)
  assert.equal(far.x + far.width, viewport.width - 12)
  assert.equal(far.y + far.height, viewport.height - 12)
  const near = clampGeometry(moveGeometry(box, { x: 0, y: 0 }, { x: -10_000, y: -10_000 }), viewport)
  assert.deepEqual([near.x, near.y], [12, 12])
})

test('resize has minimum dimensions and never pushes the window off-screen', () => {
  const box = defaultGeometry(viewport)
  const tiny = resizeGeometry(box, { x: 0, y: 0 }, { x: -10_000, y: -10_000 }, viewport)
  assert.equal(tiny.width, FLOAT_MIN_WIDTH)
  assert.equal(tiny.height, FLOAT_MIN_HEIGHT)
  const big = clampGeometry(resizeGeometry(box, { x: 0, y: 0 }, { x: 10_000, y: 10_000 }, viewport), viewport)
  assert.ok(big.x + big.width <= viewport.width - 12)
  assert.ok(big.y + big.height <= viewport.height - 12)
})

test('a floating window opens at the chat’s lower right, above its message box', () => {
  const box = defaultGeometry({ width: 1600, height: 1000 })
  assert.deepEqual([box.width, box.height], [380, 340])
  assert.equal(box.x + box.width, 1600 - 24)
  assert.equal(box.y, 1000 - 340 - 96)
  // Never under the window bar, even in a short window.
  assert.ok(defaultGeometry({ width: 1600, height: 420 }).y >= 60)
})

test('every resize direction keeps the opposite edge fixed and clamps to the viewport', () => {
  const box = { x: 100, y: 80, width: 400, height: 300 }
  const large = { width: 900, height: 700 }
  const right = box.x + box.width
  const bottom = box.y + box.height
  const west = resizeGeometry(box, { x: 0, y: 0 }, { x: 30, y: 0 }, large, 'w')
  assert.equal(west.x + west.width, right)
  assert.equal(west.width, 370)
  const north = resizeGeometry(box, { x: 0, y: 0 }, { x: 0, y: 25 }, large, 'n')
  assert.equal(north.y + north.height, bottom)
  // The box starts at the minimum height, so a north drag cannot shrink below 300.
  assert.equal(north.height, FLOAT_MIN_HEIGHT)
  const east = resizeGeometry(box, { x: 0, y: 0 }, { x: 10_000, y: 0 }, large, 'e')
  assert.equal(east.x, box.x)
  assert.equal(east.x + east.width, large.width - 12)
  const south = resizeGeometry(box, { x: 0, y: 0 }, { x: 0, y: 10_000 }, large, 's')
  assert.equal(south.y, box.y)
  assert.equal(south.y + south.height, large.height - 12)
  const nw = resizeGeometry(box, { x: 0, y: 0 }, { x: -10_000, y: -10_000 }, large, 'nw')
  assert.equal(nw.x + nw.width, right)
  assert.equal(nw.y + nw.height, bottom)
  assert.deepEqual([nw.width, nw.height], [right - 12, bottom - 12])
  const ne = resizeGeometry(box, { x: 0, y: 0 }, { x: 10_000, y: -10_000 }, large, 'ne')
  assert.equal(ne.x, box.x)
  assert.equal(ne.y + ne.height, bottom)
  assert.equal(ne.x + ne.width, large.width - 12)
  const sw = resizeGeometry(box, { x: 0, y: 0 }, { x: -10_000, y: 10_000 }, large, 'sw')
  assert.equal(sw.x + sw.width, right)
  assert.equal(sw.y, box.y)
  assert.equal(sw.y + sw.height, large.height - 12)
  const se = resizeGeometry(box, { x: 0, y: 0 }, { x: 10_000, y: 10_000 }, large, 'se')
  assert.equal(se.x, box.x)
  assert.equal(se.y, box.y)
  assert.equal(se.x + se.width, large.width - 12)
  assert.equal(se.y + se.height, large.height - 12)
})

test('minimum-size and viewport-edge resizes never drift the anchored opposite edge', () => {
  const box = { x: 300, y: 200, width: 500, height: 400 }
  const viewport = { width: 1000, height: 800 }
  const right = box.x + box.width
  const bottom = box.y + box.height
  const cases = [
    ['w', { x: -10_000, y: 0 }, { x: EDGE, y: box.y, width: right - EDGE, height: box.height }],
    ['n', { x: 0, y: -10_000 }, { x: box.x, y: EDGE, width: box.width, height: bottom - EDGE }],
    ['nw', { x: -10_000, y: -10_000 }, { x: EDGE, y: EDGE, width: right - EDGE, height: bottom - EDGE }],
    ['ne', { x: 10_000, y: -10_000 }, { x: box.x, y: EDGE, width: viewport.width - EDGE - box.x, height: bottom - EDGE }],
    ['sw', { x: -10_000, y: 10_000 }, { x: EDGE, y: box.y, width: right - EDGE, height: viewport.height - EDGE - box.y }],
  ] as const
  for (const [direction, pointer, expected] of cases) {
    assert.deepEqual(resizeGeometry(box, { x: 0, y: 0 }, pointer, viewport, direction), expected, direction)
  }
  for (const direction of ['w', 'nw', 'sw'] as const) {
    const shrunk = resizeGeometry(box, { x: 0, y: 0 }, { x: 10_000, y: 0 }, viewport, direction)
    assert.equal(shrunk.x + shrunk.width, right, direction)
  }
  for (const direction of ['n', 'ne', 'nw'] as const) {
    const shrunk = resizeGeometry(box, { x: 0, y: 0 }, { x: 0, y: 10_000 }, viewport, direction)
    assert.equal(shrunk.y + shrunk.height, bottom, direction)
  }
  const tinyViewport = { width: 320, height: 300 }
  const tiny = resizeGeometry(box, { x: 0, y: 0 }, { x: -10_000, y: -10_000 }, tinyViewport, 'nw')
  assert.deepEqual(tiny, { x: EDGE, y: EDGE, width: FLOAT_MIN_WIDTH, height: FLOAT_MIN_HEIGHT })
})
