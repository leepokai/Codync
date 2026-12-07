import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot, openDetails, rosterRow, useEnglish } from './sandbox.ts'

const shared = async (page: Page, id: string) =>
  (await api<{ bot: { sharedMemory?: boolean | null } }>(page, 'updateBot', { id })).bot.sharedMemory

useEnglish()

test('a new bot uses what your bots share, and the switch turns it off and on again', async () => {
  const { browser, page } = await attach()
  const name = `Shared memory e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    // Unset means on: a new bot (in its own folder, like every bot) gets "yours" without anyone choosing it.
    expect(await shared(page, botId)).toBe(true)

    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'About you', exact: true }).click()
    const toggle = details.getByRole('switch', { name: 'Use what your bots share' })
    await expect(toggle).toHaveAttribute('aria-checked', 'true')

    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await expect.poll(() => shared(page, botId!)).toBe(false)
    // Remembering you stays this bot's switch, on, but with nowhere to keep it the bot keeps only the work.
    await expect(details.getByRole('switch', { name: 'Remember things about you' })).toHaveAttribute('aria-checked', 'true')
    await expect(details.getByText('Off: this bot remembers only the work, nothing about you as a person.')).toBeVisible()

    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await expect.poll(() => shared(page, botId!)).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
