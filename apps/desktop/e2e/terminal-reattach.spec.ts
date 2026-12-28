import { test, expect } from '@playwright/test'
import { attach, echoBot, freezeHost, setPref, withPrefs } from './sandbox.ts'

// A terminal whose stream died while the computer was away (renderer/lib/terminal-follow.ts) reattaches once it is back:
// its scrollback comes again and it takes keys, instead of giving up after a few quick failures. Not on Windows (freezeHost).
test('a terminal reattaches after its computer stopped answering for a while', async () => {
  test.skip(process.platform === 'win32', 'freezeHost stops the host with SIGSTOP')
  test.setTimeout(180_000)
  const { browser, page } = await attach()
  await setPref(page, 'macAccountOnboardingCompleted', true)
  const restore = await withPrefs(page, { listHidden: false, panelLayout: [{ tabs: [], shown: null }] })
  const name = `Terminal reattach ${Date.now()}`
  let thaw: (() => void) | undefined
  try {
    await echoBot(page, name)
    await page.locator('.roster-row', { hasText: name }).first().click()
    await page.locator('.title-pill').click()
    const panel = page.locator('.side-panel .details-panel')
    await panel.getByRole('button', { name: 'Open a view', exact: true }).first().click()
    await panel.locator('.panel-choice', { hasText: 'Terminal' }).click()
    const terminal = panel.locator('.terminal-tab')
    await expect(terminal.locator('.xterm')).toBeVisible({ timeout: 15_000 })
    await page.keyboard.type('echo before-away\n')
    await expect(terminal).toContainText('before-away', { timeout: 15_000 })

    await expect(terminal.locator('.terminal-tab-ended')).toHaveCount(0)
    thaw = freezeHost()
    // eslint-disable-next-line no-restricted-syntax -- a duration the app needs: past the stream's 45 s idle timeout (main/host-proxy.ts), so the stream it had is gone for sure
    await page.waitForTimeout(50_000)
    thaw()
    thaw = undefined

    // The host replays the scrollback on the new stream, and what is typed now reaches the same shell.
    await expect(terminal).toContainText('before-away', { timeout: 30_000 })
    await terminal.locator('.xterm').click()
    await page.keyboard.type('echo after-away\n')
    await expect(terminal).toContainText('after-away', { timeout: 30_000 })
    await expect(terminal.locator('.terminal-tab-ended')).toHaveCount(0)
  } finally {
    thaw?.()
    await restore()
    await browser.close()
  }
})
