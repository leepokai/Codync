import { test, expect } from '@playwright/test'
import type { AccountState } from '../src/shared/ipc.ts'
import { attach } from './sandbox.ts'

// CI runs this on each shard before the suite: `npm run dev` prints the test account before the app trades its ticket
// for a session, and the app only records a failure, so the account specs would just skip.
test('the sandbox app is signed into its test account', async () => {
  test.skip(!process.env.CODYNC_E2E_ACCOUNT, 'Run by CI on a sandbox it gave a Clerk key (CODYNC_E2E_ACCOUNT=1).')
  const { browser, page } = await attach()
  try {
    const state = () => page.evaluate(() => (window as unknown as { codync: { account: { state(): Promise<AccountState> } } }).codync.account.state())
    await expect.poll(async () => {
      const { user, error } = await state()
      return user ? 'signed in' : (error ?? 'no session yet')
    }, { timeout: 60_000 }).toBe('signed in')
  } finally {
    await browser.close()
  }
})
