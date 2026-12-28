import assert from 'node:assert/strict'
import { test } from 'node:test'
import { openPlanThread } from './plan-notice-open.ts'

test('a Planning notice opens its thread in the panel, or on the Threads page once it left the bot work', () => {
  const opened: string[] = []
  const onPage = () => opened.push('page')
  assert.equal(openPlanThread('p', (id) => (opened.push(`panel:${id}`), true), onPage), true)
  assert.deepEqual(opened.splice(0), ['panel:p'], 'the panel took it: the window stays')
  assert.equal(openPlanThread('p', () => false, onPage), false)
  assert.deepEqual(opened.splice(0), ['page'], 'no tab for it: the Threads page')
  assert.equal(openPlanThread('p', null, onPage), false)
  assert.deepEqual(opened.splice(0), ['page'], 'outside a chat')
})
