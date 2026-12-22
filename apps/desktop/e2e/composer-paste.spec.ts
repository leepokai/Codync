import { test, expect, type Locator, type Page } from '@playwright/test'
import { api, attach, echoBot, hostStore, rosterRow, useEnglish } from './sandbox.ts'

useEnglish()

// A 1×1 PNG, as a screenshot tool or a browser puts an image on the clipboard.
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='

/** ⌘V into the field as the browser reports it: `text` as plain text and, with `image`, a copied PNG the event holds. */
const paste = (field: Locator, text: string, image: boolean) =>
  field.evaluate((el, { text, image, png }) => {
    const data = new DataTransfer()
    if (text) data.setData('text/plain', text)
    if (image) data.items.add(new File([Uint8Array.from(atob(png), (c) => c.charCodeAt(0))], 'shot.png', { type: 'image/png' }))
    el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }))
  }, { text, image, png: PNG })

/** The `pasted` texts the host stored with the bot's last message. */
const lastPasted = (botId: string) =>
  hostStore((db) => {
    const row = db.prepare("SELECT data FROM entries WHERE bot_id = ? AND kind = 'user' ORDER BY seq DESC LIMIT 1").get(botId) as { data: string } | undefined
    return row ? (JSON.parse(row.data) as { pasted?: string[] }).pasted ?? [] : null
  })

async function openChat(page: Page, name: string) {
  const bot = await echoBot(page, name)
  // The computer's own clipboard holds only text, so the files a paste carries are the event's.
  await page.evaluate(() => window.codync.app.copy('codync paste e2e'))
  await expect.poll(() => page.evaluate(() => window.codync.app.readClipboardFiles())).toEqual([])
  await rosterRow(page, name).click()
  const field = page.locator('.chat-view .composer-input')
  await field.click()
  return { bot, field }
}

test('a paste of text and an image attaches the image and keeps the text, marked as pasted', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const { bot, field } = await openChat(page, `Paste both e2e ${Date.now()}`)
    botId = bot.id
    const remove = page.getByRole('button', { name: 'Remove shot.png', exact: true })

    await paste(field, 'what is in this picture', true)
    await expect(remove).toBeVisible()
    await expect(field).toHaveAttribute('data-value', 'what is in this picture')
    await page.screenshot({ path: test.info().outputPath('paste-both.png') })

    // Sent, the text goes out marked as pasted, as a paste of text alone does.
    await field.press('Enter')
    await expect.poll(() => lastPasted(bot.id)).toEqual(['what is in this picture'])
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a paste of an image alone attaches it and leaves the field as it was', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const { bot, field } = await openChat(page, `Paste image e2e ${Date.now()}`)
    botId = bot.id
    await paste(field, 'draft', false)
    await expect(field).toHaveAttribute('data-value', 'draft')

    await paste(field, '', true)
    await expect(page.getByRole('button', { name: 'Remove shot.png', exact: true })).toBeVisible()
    await expect(field).toHaveAttribute('data-value', 'draft')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
