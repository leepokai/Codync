import { test, expect } from '@playwright/test'
import { api, attach, openDetails, setPref } from './sandbox.ts'

type Saved = { routines: { id: string; triggers: { type: string; expression?: string }[]; nextRunAt?: number | null; enabled: boolean }[] }

/** The hour and minute an instant reads in a time zone. */
const wallClock = (at: number, timeZone: string) =>
  new Intl.DateTimeFormat('en-GB', { timeZone, hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(new Date(at))

test('a custom cron saved under the old parser keeps its next run, is edited in place, and a cron the host no longer reads is refused', async () => {
  const { browser, page } = await attach()
  const name = `Routine cron e2e ${Date.now()}`
  const zone = 'America/New_York'
  let botId: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [], notify: false })
    botId = bot.id
    // A step from one number: croner 5 alone rejects it, Codync reads it as before (every 15 minutes from :05).
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', {
      botId, name: 'Stepped', instruction: 'Report once', triggers: [{ type: 'cron', expression: '5/15 9 * * *', timeZone: zone }], timeoutSeconds: 3600,
    })
    const saved = async () => (await api<Saved>(page, 'routines', { botId })).routines.find((r) => r.id === routine.id)
    const first = await saved()
    expect(first?.enabled).toBe(true)
    expect(['09:05', '09:20', '09:35', '09:50']).toContain(wallClock(first!.nextRunAt!, zone))

    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Details')
    await page.locator('.routines-card', { hasText: 'Stepped' }).locator('.routine-row').click()
    const editor = page.locator('.routine-editor')
    const cron = editor.getByLabel('Cron', { exact: true })
    const preview = editor.locator('.schedule-preview')
    await expect(cron).toHaveValue('5/15 9 * * *')
    await expect(preview).toContainText(zone)
    await expect(preview).toContainText('Next ')

    // A cron croner 5 rejects in every form (a month name in the weekday field) is refused before saving.
    await cron.fill('0 9 * * jan')
    await expect(preview).toContainText("This isn't a valid cron expression")

    // An empty list entry, which croner 3 skipped, still reads and saves.
    await cron.fill('0 9 1,,15 * *')
    await expect(preview).toContainText('Next ')
    await editor.getByRole('button', { name: 'Save changes' }).click()
    await expect.poll(async () => (await saved())?.triggers[0]?.expression).toBe('0 9 1,,15 * *')
    const edited = await saved()
    expect(edited?.enabled).toBe(true)
    expect(wallClock(edited!.nextRunAt!, zone)).toBe('09:00')
    expect([1, 15]).toContain(Number(new Intl.DateTimeFormat('en-US', { timeZone: zone, day: 'numeric' }).format(new Date(edited!.nextRunAt!))))
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
