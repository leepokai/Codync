import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// Shared through the real host/MCP path, so the host stamps what can be previewed.
test('a shared PDF or text file opens in the app, its content never run', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const name = `File preview ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'share-previews' })
    await page.locator('.roster-row', { hasText: name }).click()
    const card = (file: string) => page.locator('.file-card', { hasText: file })
    const sheet = page.getByRole('dialog')
    const close = () => page.keyboard.press('Escape').then(() => expect(sheet).toBeHidden())

    await card('page.html').click()
    await expect(sheet.locator('.file-preview-text')).toContainText('<script>document.title = "ran"</script>')
    await expect(sheet.locator('h1')).toHaveCount(0)
    await close()

    await card('locked.pdf').click()
    await expect(sheet).toContainText("Can't preview this file here")
    await close()

    await card('homework.pdf').focus()
    await page.keyboard.press('Enter')
    await expect(sheet.locator('.file-preview-pdf')).toHaveAttribute('src', /^codync-preview:/)
    await expect.poll(() => page.frames().some((f) => f.url().startsWith('chrome-extension://'))).toBe(true)
    // eslint-disable-next-line no-restricted-syntax -- the PDF viewer paints in a frame of its own and says nothing when done
    await page.waitForTimeout(1500)
    if (process.env.PREVIEW_SHOT) await page.screenshot({ path: process.env.PREVIEW_SHOT })
    // An artifact that arrives behind the open preview still loads in its own frame.
    await page.evaluate(() => {
      const frame = document.createElement('iframe')
      frame.src = 'codync-artifact://00000000-0000-0000-0000-000000000000/?v=1&preview'
      document.body.append(frame)
    })
    await expect.poll(() => page.frames().some((f) => f.url().startsWith('codync-artifact://'))).toBe(true)
    await page.evaluate(() => document.querySelector('body > iframe')?.remove())
    // The whole page is one link: it opens nothing and leaves the app where it was.
    const app = page.url()
    await sheet.locator('.file-preview-pdf').click()
    // eslint-disable-next-line no-restricted-syntax -- checks that nothing happens
    await page.waitForTimeout(1500)
    expect(page.url()).toBe(app)
    await expect(sheet.locator('.file-preview-pdf')).toBeVisible()
    expect(page.context().pages().filter((p) => p.url().includes('/left'))).toHaveLength(0)
    // Focus is in the PDF now, which keeps Escape for itself: the close button leaves.
    await sheet.getByRole('button', { name: 'Close', exact: true }).click()
    await expect(sheet).toBeHidden()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
