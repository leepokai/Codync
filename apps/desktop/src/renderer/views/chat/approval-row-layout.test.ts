import assert from 'node:assert/strict'
import { test } from 'node:test'
import { trackBody } from '../../../shared/analytics.ts'
import { approvalRowOverflow } from './approval-row-layout.ts'

const row = { x: 100, width: 400 }
const end = { x: 300, width: 150 }
const chevron = { x: 470, width: 12 }
const size = { scrollWidth: 400, clientWidth: 400 }

test('a settled approval row truncated inside its bounds reports no overflow', () => {
  assert.equal(approvalRowOverflow(row, end, chevron, size), false)
})

test('an outcome crossing the chevron or row is the returning overflow', () => {
  assert.equal(approvalRowOverflow(row, { ...end, width: 180 }, chevron, size), true, 'outcome reaches the chevron')
  assert.equal(approvalRowOverflow(row, { ...end, width: 210 }, chevron, size), true, 'outcome crosses the row')
})

test('a chevron or row content outside the row is reported without request text', () => {
  assert.equal(approvalRowOverflow(row, end, { x: 495, width: 12 }, size), true, 'chevron crosses the row')
  assert.equal(approvalRowOverflow(row, end, chevron, { ...size, scrollWidth: 402 }), true, 'row content overflows')
})

test('the approval overflow report carries only its layout, never request text or paths', () => {
  assert.deepEqual(trackBody({ event: 'approval_outcome_overflow', layout: 'single' }), {
    event: 'approval_outcome_overflow',
    app: 'desktop',
    layout: 'single',
  })
})
