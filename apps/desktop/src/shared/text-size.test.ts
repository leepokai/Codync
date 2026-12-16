import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clampTextSize, DEFAULT_TEXT_SIZE, MAX_TEXT_SIZE, MIN_TEXT_SIZE, stepTextSize, TEXT_SIZES } from './text-size.ts'

test('the desktop text sizes are every whole point from 11 through 18, with 12 the default', () => {
  assert.deepEqual(TEXT_SIZES, [11, 12, 13, 14, 15, 16, 17, 18])
  assert.equal(MIN_TEXT_SIZE, 11)
  assert.equal(DEFAULT_TEXT_SIZE, 12)
  assert.equal(MAX_TEXT_SIZE, 18)
})

test('a text size is rounded to a whole point and clamped to the range', () => {
  assert.equal(clampTextSize(10), 11)
  assert.equal(clampTextSize(19), 18)
  assert.equal(clampTextSize(13.4), 13)
  assert.equal(clampTextSize(13.5), 14)
  assert.equal(clampTextSize(Number.NaN), 12)
  assert.equal(clampTextSize(Number.POSITIVE_INFINITY), 12)
})

test('stepping moves one whole point and stays at either end', () => {
  assert.equal(stepTextSize(16, true), 17)
  assert.equal(stepTextSize(17, true), 18)
  assert.equal(stepTextSize(18, true), 18)
  assert.equal(stepTextSize(12, false), 11)
  assert.equal(stepTextSize(11, false), 11)
})
