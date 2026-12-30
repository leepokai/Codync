import assert from 'node:assert/strict'
import { test } from 'node:test'
import { oneLine } from './one-line.ts'

// The same cases as the phones' `OneLineTests`.
test('line breaks become spaces, and none stay at the ends', () => {
  for (const [text, line] of [
    ['Sprint planning', 'Sprint planning'],
    ['Sprint\nplanning', 'Sprint planning'],
    ['\r\nSprint\r\n\r\nplanning\n', 'Sprint planning'],
    ['Sprint\u2028planning', 'Sprint planning'],
    ['Sprint ', 'Sprint '],
    ['\n', ''],
    ['', ''],
  ]) assert.equal(oneLine(text), line)
})
