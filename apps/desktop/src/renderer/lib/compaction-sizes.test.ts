import assert from 'node:assert/strict'
import { test } from 'node:test'
import { fitSize, parseTypedSize } from './compaction-sizes.ts'

const million = { min: 50_000, max: 960_000, step: 10_000, presets: [100_000, 200_000, 300_000] }

test('a typed size goes to the nearest 10K the window takes', () => {
  assert.deepEqual([354_000, 355_000, 10_000, 5_000_000].map((n) => fitSize(million, n)), [350_000, 360_000, 50_000, 960_000])
})

test('a size is typed in thousands of tokens', () => {
  assert.deepEqual(['350', '350k', ' 1.5K ', 'abc', '', '0', '-5'].map(parseTypedSize), [350_000, 350_000, 1500, null, null, null, null])
})
