import { test, expect } from '@playwright/test'
import type { BrowserState } from '../src/shared/models.ts'
import { api, attach, openDetails, openPage, rosterRow, withPrefs, workBot } from './sandbox.ts'

test('the Browser page lists the connected computer before any browser opens', async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { listHidden: false, desktopSidebarWidth: 300 })
  try {
    const entry = page.locator('[data-page="browser"]')
    const globe = entry.locator('[data-symbol="globe"]')
    const header = page.locator('.sidebar-header')
    await openPage(page, 'Threads')
    await expect(globe).toBeVisible()
    await expect(entry).not.toHaveAttribute('aria-current', 'page')
    await expect(header).toContainText('Threads')
    await page.mouse.move(1, 1)
    // A saved width can still be animating when the rail first becomes clickable.
    await page.locator('.sidebar').evaluate(async (bar) => { await Promise.all(bar.getAnimations().map((a) => a.finished)) })
    const bounds = await header.boundingBox()
    await page.screenshot({ path: '../../host/target/header-threads.png' })
    await entry.click()
    await expect(entry).toHaveAttribute('aria-current', 'page')
    await expect(globe).toBeVisible()
    await expect(header.locator('[data-symbol="globe"]')).toBeVisible()
    await expect(header).toHaveText('Browser')
    await expect(header.getByRole('button')).toHaveCount(0)
    await expect.poll(() => header.boundingBox()).toEqual(bounds)
    const manager = page.locator('.browser-manager')
    await expect(manager.getByText('No open browsers')).toBeVisible()
    const { setup } = (await api<{ browser: BrowserState }>(page, 'hello', {})).browser
    const status = manager.getByRole('status').first()
    if (setup.state === 'failed') {
      await expect(status).toContainText("The browser couldn't be downloaded.")
      await manager.getByRole('button', { name: 'Try again' }).click()
      await expect(status).toContainText("The browser couldn't be downloaded.")
    } else {
      await expect(status).toHaveText(setup.state === 'ready' ? 'Ready' : 'Not installed')
    }
    await expect(manager.locator('.browser-view')).toHaveCount(0)
    await page.mouse.move(1, 1)
    await page.screenshot({ path: '../../host/target/header-browser.png' })
    await entry.click()
    await expect(page.locator('.sidebar')).toHaveCSS('width', '0px')
    await expect(globe).toBeVisible()
    await page.mouse.move(1, 1)
    await page.screenshot({ path: '../../host/target/header-folded.png' })
    await page.getByRole('button', { name: 'Toggle Sidebar', exact: true }).click()
    await expect(manager.getByText('No open browsers')).toBeVisible()
  } finally {
    await restore()
    await openPage(page, 'Bots')
    await browser.close()
  }
})

// docs/features/bot-browser.md: a bot's Browser switch is off until the user turns it on; the first one on has the
// computer download the browser. A test's host doesn't (`test_host::downloads_the_browser`): it says the download failed.
test('the Browser switch turns on, says why the download failed and offers to try again', async () => {
  const { browser, page } = await attach()
  const name = `Browser e2e ${Date.now()}`
  test.skip((await api<{ browser: BrowserState }>(page, 'hello', {})).browser.setup.state === 'ready', 'This sandbox was given the browser.')
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    const tab = await openDetails(page, 'Computer')
    const card = tab.locator('.outlined-card', { hasText: 'A browser of its own for this bot' })
    const toggle = card.getByRole('switch', { name: 'Browser' })
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await expect(card.getByRole('button')).toHaveCount(0)

    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await expect(card.getByRole('alert')).toContainText("The browser couldn't be downloaded.")
    for (const [label, initial] of [['Sign-in reminders', true], ['Keep idle tabs for 30 minutes', false]] as const) {
      const setting = card.getByRole('switch', { name: label })
      const title = card.getByText(label, { exact: true })
      await expect(title).toBeVisible()
      await expect.poll(async () => (await title.boundingBox())?.width ?? 0).toBeGreaterThan(100)
      await expect(setting).toHaveAttribute('aria-checked', String(initial))
      await setting.click()
      await expect(setting).toHaveAttribute('aria-checked', String(!initial))
      await setting.click()
      await expect(setting).toHaveAttribute('aria-checked', String(initial))
    }
    await page.screenshot({ path: '../../host/target/browser-preferences.png' })
    await card.getByRole('button', { name: 'Try again' }).click()
    await expect(card.getByRole('alert')).toBeVisible()

    await toggle.click()
    await expect(card.getByRole('alert')).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
