import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot, useEnglish } from './sandbox.ts'

useEnglish()

const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='

/** Pastes into the open chat's field as the browser reports it, with text and/or a copied PNG. */
const paste = (page: Page, text: string, image: boolean) => page.locator('.chat-view .composer-input').evaluate((field, { text, image, png }) => {
  const data = new DataTransfer()
  if (text) data.setData('text/plain', text)
  if (image) {
    const bytes = Uint8Array.from(atob(png), (c) => c.charCodeAt(0))
    data.items.add(new File([bytes], 'shot.png', { type: 'image/png' }))
  }
  field.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }))
}, { text, image, png })

test('a pasted image becomes a removable attachment, and a mixed paste keeps its text', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const name = `Paste image ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    // The paste itself carries the files here: text on the computer's clipboard keeps it out of the way.
    await page.evaluate(() => window.codync.app.copy('codync paste test'))
    await expect.poll(() => page.evaluate(() => window.codync.app.readClipboardFiles())).toEqual([])
    await page.locator('.roster-row', { hasText: name }).click()
    const field = page.locator('.chat-view .composer-input')
    await expect(field).toBeVisible()
    await field.click()
    const removeShot = page.getByRole('button', { name: 'Remove shot.png', exact: true })

    await paste(page, '', true)
    await expect(removeShot).toBeVisible()
    await expect(field).toHaveAttribute('data-value', '')
    await expect(page.locator('.attachment-tile[title="shot.png"]')).toBeVisible()

    await removeShot.click()
    await expect(removeShot).toHaveCount(0)

    await paste(page, 'caption', true)
    await expect(removeShot).toBeVisible()
    await expect(field).toHaveAttribute('data-value', 'caption')

    await paste(page, ' and words', false)
    await expect(field).toHaveAttribute('data-value', 'caption and words')
    await expect(page.locator('.file-chips .attachment-remove, .file-chips .file-chip-remove')).toHaveCount(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
