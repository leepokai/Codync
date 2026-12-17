import assert from 'node:assert/strict'
import { test } from 'node:test'
import { offersBotPause, pauseEcho } from './host-pause.ts'

// A version is not a capability. 2.58.1 is a current host number and still has no pause until hello says so.
test('pause is offered only when hello says botPause', () => {
  assert.equal(offersBotPause('2.58.1', undefined), false, 'a current version without the flag ignores paused')
  assert.equal(offersBotPause('2.58.1', false), false, 'an explicit false is not support')
  assert.equal(offersBotPause('2.56.0', undefined), false)
  assert.equal(offersBotPause('2.55.0', undefined), false)
  assert.equal(offersBotPause(null, undefined), false, 'no hello yet')
  assert.equal(offersBotPause(null, false), false)
  assert.equal(offersBotPause('2.50.0', true), true, 'the flag is enough on its own')
  assert.equal(offersBotPause(null, true), true)
  assert.equal(offersBotPause('2.58.1', true), true)
})

test('an updateBot answer that omits paused did not pause the bot', () => {
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', name: 'Bot' } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(false, { bot: { id: 'b', name: 'Bot' } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', paused: false } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', paused: true } }), { applied: true, paused: true })
  assert.deepEqual(pauseEcho(false, { bot: { id: 'b', paused: false } }), { applied: true, paused: false })
  assert.deepEqual(pauseEcho(false, { bot: { id: 'b', paused: true } }), { applied: false, paused: true })
  assert.deepEqual(pauseEcho(true, {}), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, { bot: { id: 'b', paused: 'yes' } }), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, null), { applied: false, paused: false })
  assert.deepEqual(pauseEcho(true, { bot: [] }), { applied: false, paused: false })
})
