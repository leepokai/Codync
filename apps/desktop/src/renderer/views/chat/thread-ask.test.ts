import assert from 'node:assert/strict'
import { test } from 'node:test'
import { threadAskLine } from './thread-ask.ts'

const ask = { taskId: 't', title: 'Fix login', status: 'done' }
const line = (more: object) => threadAskLine({ ...ask, ...more }, (s) => s)

test("a thread's question names its app, a lowered answer and work still going, and nothing else", () => {
  assert.deepEqual(line({}), { failed: false, details: [] })
  assert.deepEqual(line({ status: 'queued' }).details, ['Working'])
  assert.deepEqual(line({ app: { label: 'Cursor' }, held: 'ask', status: 'working' }).details, ['Cursor', 'Answer held to Ask', 'Working'])
  assert.deepEqual(line({ app: { label: 'Cursor' } }).details, ['Cursor'])
  assert.deepEqual(line({ status: 'failed' }), { failed: true, details: [] })
})
