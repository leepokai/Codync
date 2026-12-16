import assert from 'node:assert/strict'
import { afterEach, test } from 'node:test'
import { codyncUser } from './codync-user.ts'

const saved = process.env.CODYNC_USER
afterEach(() => {
  if (saved === undefined) delete process.env.CODYNC_USER
  else process.env.CODYNC_USER = saved
})

test('CODYNC_USER names the person before the OS user', () => {
  process.env.CODYNC_USER = 'alice'
  assert.equal(codyncUser('shared'), 'alice')
  process.env.CODYNC_USER = ' '
  assert.equal(codyncUser('shared'), 'shared')
  delete process.env.CODYNC_USER
  assert.equal(codyncUser('shared'), 'shared')
})

test('a login the host would refuse names no one', () => {
  process.env.CODYNC_USER = 'Alice Martin'
  assert.equal(codyncUser('shared'), null)
  process.env.CODYNC_USER = 'a'.repeat(65)
  assert.equal(codyncUser(undefined), null)
  delete process.env.CODYNC_USER
  assert.equal(codyncUser(undefined), null)
})
