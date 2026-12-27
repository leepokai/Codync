import { test, expect } from '@playwright/test'
import { api, attach, echoBot, openDetails, setPref } from './sandbox.ts'

test('in Italian a routine row, its editor, the preview and the run settings read translated', async () => {
  const { browser, page } = await attach()
  const name = `Routine locale e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await setPref(page, 'appLanguage', 'it')
    await page.reload()
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [], notify: false })
    botId = bot.id
    await api(page, 'saveRoutine', {
      botId, name: 'Daily check', instruction: 'Report once', triggers: [{ type: 'cron', expression: '0 9 * * *', timeZone: 'Europe/Rome' }], timeoutSeconds: 3600,
    })
    await api(page, 'saveRoutine', { botId, name: 'Bot interval', instruction: 'Report once', triggers: [{ type: 'interval', seconds: 600 }], timeoutSeconds: 90 })
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Dettagli')

    const daily = page.locator('.routines-card', { hasText: 'Daily check' })
    await expect(daily).toContainText('Ogni giorno alle 09:00 · Europe/Rome')
    await daily.locator('.routine-row').click()

    const segmented = page.locator('.routine-form .segmented')
    await expect(segmented.getByRole('tab', { name: 'Pianificazione' })).toHaveAttribute('aria-selected', 'true')
    await expect(segmented.getByRole('tab', { name: 'Webhook' })).toBeVisible()
    // The capsule sits on the chosen word, whatever its width.
    const thumbFits = () => segmented.evaluate((el) => {
      const thumb = el.querySelector<HTMLElement>('.segmented-thumb')!.getBoundingClientRect()
      const on = el.querySelector<HTMLElement>('.segmented-option[data-active]')!.getBoundingClientRect()
      return Math.abs(thumb.left - on.left) < 1.5 && Math.abs(thumb.width - on.width) < 1.5
    })
    await expect.poll(thumbFits).toBe(true)
    await expect(page.locator('.schedule-preview')).toContainText('Ogni giorno alle 09:00 · Europe/Rome')
    await expect(page.locator('.schedule-preview')).toContainText('Prossima esecuzione:')
    await expect(page.locator('.routine-advanced')).toContainText('Impostazioni di esecuzione')
    await expect(page.locator('.routine-advanced')).toContainText('Timeout 1 ora')
    await page.locator('.routine-advanced').click()
    await expect(page.locator('.routine-form').getByText('secondi', { exact: true })).toBeVisible()

    await segmented.getByRole('tab', { name: 'Webhook' }).click()
    await expect.poll(thumbFits).toBe(true)
    await page.keyboard.press('Escape')

    await page.locator('.routines-card', { hasText: 'Bot interval' }).locator('.routine-row').click()
    await expect(segmented.getByRole('tab', { name: 'Impostato dal bot' })).toHaveAttribute('aria-selected', 'true')
    await expect(page.locator('.routine-note')).toContainText('Configurato dal bot. Scegli Pianificazione o Webhook per sostituirlo.')
    await expect(page.locator('.routine-advanced')).toContainText('Timeout 90 secondi')
    await page.keyboard.press('Escape')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

/** An instant as the host writes it: the computer's clock, then its zone's short name. */
const clockTime = (at: number) => {
  const d = new Date(at)
  const two = (n: number) => String(n).padStart(2, '0')
  return new RegExp(`${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())} \\([^)]+\\)`)
}

test("a one-time routine reads on the computer's clock and a stepped cron as its minutes, in English and Traditional Chinese, and editing keeps the time", async ({}, info) => {
  const { browser, page } = await attach()
  const name = `Routine once e2e ${Date.now()}`
  const at = Math.floor(Date.now() / 60_000) * 60_000 + 2 * 86_400_000
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'One time', instruction: 'Report once', triggers: [{ type: 'once', at }], timeoutSeconds: 3600 })
    const cron = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'Stepped', instruction: 'Report', triggers: [{ type: 'cron', expression: '*/15 * * * *', timeZone: 'Asia/Taipei' }], timeoutSeconds: 3600 })
    // Off, or a run at the quarter hour would show in its row instead of its schedule.
    await api(page, 'setRoutineEnabled', { botId, id: cron.routine.id, enabled: false })
    const once = page.locator('.routines-card', { hasText: 'One time' })
    const stepped = page.locator('.routines-card', { hasText: 'Stepped' })
    const editor = page.locator('.routine-editor')
    const reads = [
      { language: 'en', details: 'Details', once: 'Once at ', stepped: 'Every 15 minutes', save: 'Save changes' },
      { language: 'zh-Hant', details: '詳情', once: '一次：', stepped: '每 15 分鐘', save: '儲存變更' },
    ]
    for (const words of reads) {
      await setPref(page, 'appLanguage', words.language)
      await page.reload()
      await page.locator('.roster-row', { hasText: name }).click()
      await openDetails(page, words.details)
      const time = new RegExp(words.once + clockTime(at).source)
      await expect(once).toContainText(time)
      await expect(stepped).toContainText(words.stepped)
      await page.screenshot({ path: info.outputPath(`${words.language}-list.png`) })

      await stepped.locator('.routine-row').click()
      await expect(editor.locator('.schedule-preview')).toContainText(words.stepped)
      await page.keyboard.press('Escape')
      await expect(editor).toHaveCount(0)

      await once.locator('.routine-row').click()
      await expect(editor.locator('.routine-note')).toContainText(time)
      await page.screenshot({ path: info.outputPath(`${words.language}-editor.png`) })
      await editor.locator('textarea').fill(`Report in ${words.language}`)
      await editor.getByRole('button', { name: words.save }).click()
      await expect(editor).toHaveCount(0)
      const saved = (await api<{ routines: { id: string; instruction: string; triggers: unknown[]; nextRunAt?: number }[] }>(page, 'routines', { botId })).routines.find((r) => r.id === routine.id)
      expect(saved).toMatchObject({ instruction: `Report in ${words.language}`, triggers: [{ type: 'once', at }], nextRunAt: at })
      await expect(once).toContainText(time)
    }
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
