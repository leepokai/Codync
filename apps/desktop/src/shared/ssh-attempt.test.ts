import assert from 'node:assert/strict'
import { test } from 'node:test'
import { attemptStatus } from '../main/ssh-attempt.ts'

test('a live attempt writes its status; a cancelled one writes nothing and reports once', () => {
  const token = { cancelled: false }
  const written: string[] = []
  let stale = 0
  const show = attemptStatus(token, (s: string) => written.push(s), () => stale++)
  show('Reading the host key…')
  assert.deepEqual(written, ['Reading the host key…'])
  assert.equal(stale, 0)
  token.cancelled = true
  show('Signing in…')
  assert.deepEqual(written, ['Reading the host key…'])
  assert.equal(stale, 1)
})
