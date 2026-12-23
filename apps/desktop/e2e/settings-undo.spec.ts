import { test, expect, type Page } from '@playwright/test'
import { api, attach, freezeHost, openDetails, openPage, rosterRow } from './sandbox.ts'

type Bot = { notificationLevel?: string | null }

/** Counts the bot saves the app sends from here on, for `savesSent`. The page's reload takes it out. */
const countSaves = (page: Page) =>
  page.evaluate(async () => {
    const url = '/client/host-client.ts'
    const { HostClient } = (await import(url)) as { HostClient: { prototype: { call: (method: string, ...rest: unknown[]) => Promise<unknown> } } }
    const state = window as unknown as { savesSent: number }
    const { call } = HostClient.prototype
    state.savesSent = 0
    HostClient.prototype.call = function (method, ...rest) {
      if (method === 'updateBot') state.savesSent += 1
      return call.call(this, method, ...rest)
    }
  })
const savesSent = (page: Page) => page.evaluate(() => (window as unknown as { savesSent: number }).savesSent)

// The Settings tab saves as you edit, and the answer to a save used to put back what was undone meanwhile.
test('a setting changed back while its save is out stays changed back, here and on the computer', async () => {
  test.skip(process.platform === 'win32', 'freezeHost stops the host with SIGSTOP')
  const { browser, page } = await attach()
  let botId: string | undefined
  let thaw: (() => void) | undefined
  try {
    const name = `Undo e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'true', connectors: [], skills: [], notify: true })
    botId = bot.id
    const level = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot.notificationLevel ?? null
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Settings')
    const row = details.locator('.card-row', { hasText: 'Notification level' })
    await row.scrollIntoViewIfNeeded()
    const choose = async (from: string, to: string) => {
      await row.locator(`.choice-picker[title="${from}"]`).click()
      await page.getByRole('menuitemradio', { name: new RegExp(`^${to}`) }).click()
      await expect(row.locator(`.choice-picker[title="${to}"]`)).toBeVisible()
    }

    await countSaves(page)
    thaw = freezeHost()
    await choose('Follow device', 'Important')
    await expect.poll(() => savesSent(page)).toBe(1)
    await choose('Important', 'Follow device')
    thaw()
    thaw = undefined

    // The undo goes out as a save of its own, after the first one's answer.
    await expect.poll(() => savesSent(page)).toBe(2)
    await expect.poll(level).toBe(null)
    await expect(row.locator('.choice-picker[title="Follow device"]')).toBeVisible()
  } finally {
    thaw?.()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.reload()
    await browser.close()
  }
})
