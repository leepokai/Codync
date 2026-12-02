import { test, expect, chromium } from '@playwright/test'
import { attach, sandbox } from './sandbox.ts'

/**
 * Whether the window shows the app; a crashed page doesn't answer. It only connects and looks, each step bounded, so
 * one try never outlasts the wait around it: `attach()` would also set prefs on the page, which waits as long as the
 * page takes to load again (on CI, longer than the whole wait).
 */
async function showsTheApp(): Promise<boolean> {
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${sandbox().cdp}`, { timeout: 5_000 }).catch(() => null)
  if (!browser) return false
  try {
    const page = browser.contexts().flatMap((context) => context.pages()).find((p) => !p.url().startsWith('devtools://'))
    return page ? await page.locator('.nav-rail').waitFor({ timeout: 2_000 }).then(() => true, () => false) : false
  } finally {
    await browser.close()
  }
}

// A few runs within a minute leave the window down, as it should: the reloads in a row count (renderer-recovery.ts).
test('a window whose page crashed loads it again', async () => {
  const { browser, page } = await attach()
  const crashed = page.waitForEvent('crash')
  const cdp = await page.context().newCDPSession(page)
  // It never answers: the page that would goes down.
  void cdp.send('Page.crash').catch(() => {})
  await crashed
  await browser.close()
  // The reload loads the whole renderer again, which took a CI runner up to 8 s.
  await expect.poll(showsTheApp, { timeout: 40_000 }).toBe(true)
})
