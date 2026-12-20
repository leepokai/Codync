import assert from 'node:assert/strict'
import { test } from 'node:test'
import { trackBody } from '../../../shared/analytics.ts'
import { botFolderLayoutProblem } from './bot-folder-layout.ts'

const detail = { x: 16, y: 12, width: 220, height: 32 }
const path = { x: 16, y: 47, width: 260, height: 18 }
const copy = { x: 292, y: 44, width: 24, height: 24 }
const row = { scrollWidth: 348, clientWidth: 348 }

test('the fixed bot folder layout reports no problem', () => {
  assert.equal(botFolderLayoutProblem(detail, path, copy, row), null)
  assert.equal(botFolderLayoutProblem(detail, { ...path, y: detail.y + detail.height - 1 }, copy, row), null, 'one pixel of rounding is not overlap')
})

test('a path level with the description is the returning overlap', () => {
  assert.equal(botFolderLayoutProblem(detail, { ...path, y: 20 }, copy, row), 'description')
})

test('a path running under Copy path or overflowing the row is reported without its text', () => {
  assert.equal(botFolderLayoutProblem(detail, { ...path, width: 280 }, copy, row), 'copy')
  assert.equal(botFolderLayoutProblem(detail, path, copy, { ...row, scrollWidth: row.clientWidth + 2 }), 'overflow')
})

test('the layout report carries only its kind, never the path or row text', () => {
  assert.deepEqual(trackBody({ event: 'bot_folder_layout_overlap', kind: 'description' }), {
    event: 'bot_folder_layout_overlap',
    app: 'desktop',
    kind: 'description',
  })
})
