import { test, expect } from '@playwright/test'
import { api, appPage, attach, openPage } from './sandbox.ts'

type Hello = { threadKeepDays?: number }

test('Delete old threads deletes them after 30 days by default, is picked on the computer card and follows another device', async () => {
  const { browser, page } = await attach()
  let was: number | undefined
  try {
    // The sandbox's host never had a choice made, or an earlier run put 30 back: the default shows checked.
    was = (await api<Hello>(page, 'hello', {})).threadKeepDays
    expect(was, 'a host nobody chose for deletes threads after 30 days').toBe(30)
    await openPage(page, 'Computers')
    const settings = appPage(page)
    const byDefault = settings.getByRole('button', { name: 'After 30 days' }).first()
    await expect(byDefault).toBeVisible()

    // Picked here: only the chosen value reaches the computer.
    await byDefault.click()
    await page.getByRole('menuitemradio', { name: 'After 90 days' }).click()
    await expect.poll(async () => (await api<Hello>(page, 'hello', {})).threadKeepDays).toBe(90)

    // Picked on another device (a phone, the terminal UI): the card follows the host's `threadKeepDays` event.
    await api(page, 'setThreadKeepDays', { days: 0 })
    await expect(settings.getByRole('button', { name: 'Keep forever' }).first()).toBeVisible()
    await openPage(page, 'Bots')
  } finally {
    await api(page, 'setThreadKeepDays', { days: was ?? 30 }).catch(() => {})
    await browser.close()
  }
})
