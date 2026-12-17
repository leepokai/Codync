import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot } from './sandbox.ts'

type Cache = { entries: { botId: string; data: { text?: string } }[] }

/** The saved copy of the conversation holding `botId`'s chat with `text` in it, once saved. */
const savedChat = (page: Page, botId: string, text: string) => page.evaluate(([botId, text]) => {
  for (const key of Object.keys(localStorage).filter((k) => k.startsWith('codync-mirror-'))) {
    const cache = JSON.parse(localStorage.getItem(key)!) as Cache
    if (cache.entries.some((e) => e.botId === botId && e.data.text?.includes(text))) return key
  }
  return null
}, [botId, text] as const)

/** Puts a message this window failed to send into its saved chat, as a send that never arrived leaves it, and reloads. */
async function failedMessage(page: Page, key: string, botId: string, text: string) {
  const nonce = `e2e-${Date.now()}`
  await page.evaluate(([key, botId, text, nonce]) => {
    const cache = JSON.parse(localStorage.getItem(key)!) as { entries: unknown[] }
    cache.entries.push({
      id: `local-${nonce}`, seq: Number.MAX_SAFE_INTEGER, botId, rev: 0, kind: 'user', turn: 0,
      data: { text, status: 'failed', clientNonce: nonce }, createdAt: Date.now(), updatedAt: 0,
    })
    localStorage.setItem(key, JSON.stringify(cache))
  }, [key, botId, text, nonce] as const)
  await page.reload()
}

// A message that didn't go reads "Failed to send · Try again" under it, with no buttons beside it: Try again sends it,
// and Delete is in its right-click menu (docs/design/ui-conventions.md).
test('a failed message offers Try again under it and Delete in its menu', async () => {
  const { browser, page } = await attach()
  const name = `Failed send e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await echoBot(page, name)
    botId = bot.id
    await api(page, 'send', { botId, text: 'Hello' })
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    // The scripted agent answers with what it was given, the message last.
    const answer = (text: string) => chat.locator('.message.agent', { hasText: new RegExp(`${text}$`) })
    await expect(answer('Hello')).toBeVisible({ timeout: 20_000 })
    await expect.poll(() => savedChat(page, bot.id, 'Hello')).not.toBeNull()
    const key = (await savedChat(page, bot.id, 'Hello'))!

    // Delete, from the message's menu: the row under it has none.
    await failedMessage(page, key, bot.id, 'Delete me')
    await page.locator('.roster-row', { hasText: name }).click()
    const deleted = chat.locator('.message.user', { hasText: 'Delete me' })
    await expect(deleted.getByText('Failed to send')).toBeVisible()
    await expect(deleted.getByRole('button', { name: 'Try again' })).toBeVisible()
    await expect(deleted.getByRole('button', { name: 'Delete' })).toHaveCount(0)
    await expect(deleted.getByRole('button', { name: 'Resend' })).toHaveCount(0)
    await page.screenshot({ path: 'test-results/failed-send-row.png' })
    await deleted.locator('.bubble').click({ button: 'right' })
    await page.screenshot({ path: 'test-results/failed-send-menu.png' })
    await page.getByRole('menuitem', { name: 'Delete', exact: true }).click()
    await expect(deleted).toHaveCount(0)

    // A message that went has no Delete in its menu.
    await chat.locator('.message.user', { hasText: /^Hello$/ }).locator('.bubble').click({ button: 'right' })
    await expect(page.getByRole('menuitem', { name: 'Copy' })).toBeVisible()
    await expect(page.getByRole('menuitem', { name: 'Delete', exact: true })).toHaveCount(0)
    await page.keyboard.press('Escape')

    // Try again sends it: the computer gets it and the bot answers.
    await failedMessage(page, key, bot.id, 'Again please')
    await page.locator('.roster-row', { hasText: name }).click()
    const again = chat.locator('.message.user', { hasText: 'Again please' })
    await again.getByRole('button', { name: 'Try again' }).click()
    await expect(answer('Again please')).toBeVisible({ timeout: 20_000 })
    await expect(again.getByText('Failed to send')).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
