import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clock } from './clock.ts'

test('clock writes m:ss, and h:mm:ss past an hour', () => {
  assert.equal(clock(0), '0:00')
  assert.equal(clock(7.9), '0:07')
  assert.equal(clock(48), '0:48')
  assert.equal(clock(600), '10:00')
  assert.equal(clock(3725), '1:02:05')
})
