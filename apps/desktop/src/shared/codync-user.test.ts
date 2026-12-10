import assert from 'node:assert/strict'
import { test } from 'node:test'
import { codyncUser } from './codync-user.ts'

test('CODYNC_USER names the person before the OS user', () => {
  assert.equal(codyncUser('alice', 'shared'), 'alice')
  assert.equal(codyncUser(' ', 'shared'), 'shared')
  assert.equal(codyncUser(undefined, 'shared'), 'shared')
})

test('a login the host would refuse names no one', () => {
  assert.equal(codyncUser('Alice Martin', 'shared'), null)
  assert.equal(codyncUser(undefined, undefined), null)
  assert.equal(codyncUser('a'.repeat(65), undefined), null)
})
