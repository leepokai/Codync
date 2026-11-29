import assert from 'node:assert/strict'
import { test } from 'node:test'
import { deleteTestAccount, listUsers } from './dev-account.mjs'

test('without a Clerk secret key the cleanup calls fail instead of reporting nothing to delete', async () => {
  // An empty variable wins over the shared .env.development, so no request is ever sent.
  process.env.CODYNC_CLERK_SECRET_KEY = ''
  await assert.rejects(deleteTestAccount('x'), /no Clerk secret key/)
  await assert.rejects(listUsers(), /no Clerk secret key/)
})
