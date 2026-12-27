import assert from 'node:assert/strict'
import { mkdtempSync, readdirSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { deleteTestAccount, listUsers, savedId } from './dev-account.mjs'

test('without a Clerk secret key the cleanup calls fail instead of reporting nothing to delete', async () => {
  // An empty variable wins over the shared .env.development, so no request is ever sent.
  process.env.CODYNC_CLERK_SECRET_KEY = ''
  await assert.rejects(deleteTestAccount('x'), /no Clerk secret key/)
  await assert.rejects(listUsers(), /no Clerk secret key/)
})

test('a computer id another sandbox saved first is kept, not overwritten', () => {
  const dir = mkdtempSync(join(tmpdir(), 'computer-id-'))
  const file = join(dir, 'sandbox-computer-id')
  writeFileSync(file, 'first')
  assert.equal(savedId(file), 'first')
  assert.deepEqual(readdirSync(dir), ['sandbox-computer-id'])
})

test('the first caller saves a new computer id that later callers read back', () => {
  const file = join(mkdtempSync(join(tmpdir(), 'computer-id-')), 'sandbox-computer-id')
  const id = savedId(file)
  assert.match(id, /^[0-9a-f-]{36}$/)
  assert.equal(savedId(file), id)
})
