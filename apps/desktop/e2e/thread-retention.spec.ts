import { test, expect } from '@playwright/test'
import { api, appPage, attach, openPage } from './sandbox.ts'

type Hello = { threadKeepDays?: number }

test('Delete old threads shows After 30 days, is picked on the computer card and follows another device', async () => {
  const { browser, page } = await attach()
  let was: number | undefined
  try {
    // Whatever the sandbox's host keeps now goes back at the end; the no-choice default is the host's unit tests' job.
    was = (await api<Hello>(page, 'hello', {})).threadKeepDays
    await api(page, 'setThreadKeepDays', { days: 30 })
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
    if (was !== undefined) await api(page, 'setThreadKeepDays', { days: was }).catch(() => {})
    await browser.close()
  }
})
