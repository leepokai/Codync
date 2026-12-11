import { test, expect } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setPref, workAgent } from './sandbox.ts'

type Listing = { runs: { routineId: string; status: string }[] }

test("a routine's quiet runs in a row are one counted line that opens it; a reply starts a new one", async () => {
  const { browser, page } = await attach()
  const name = `Routine runs e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(workAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const save = async (routine: string, instruction: string) =>
      (await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: routine, instruction, triggers: [{ type: 'webhook' }] })).routine.id
    const quiet = await save('Scout', 'PASS')
    const loud = await save('Digest', 'Report')
    let ran = 0
    const run = async (id: string) => {
      await api(page, 'runRoutine', { botId, id })
      ran += 1
      await expect.poll(async () => (await api<Listing>(page, 'routines', { botId })).runs.filter((r) => r.status === 'succeeded').length, { timeout: 30_000 }).toBe(ran)
    }
    await page.locator('.roster-row', { hasText: name }).click()

    for (let i = 0; i < 3; i++) await run(quiet)
    // The runs' lines, not the "Created routine" ones above them.
    const lines = page.locator('.chat-routine-notice', { hasText: 'Routine · ' })
    await expect(lines).toHaveText([/^Routine · Scout\s*\(3\)$/])

    await run(loud)
    await expect(page.locator('.bubble', { hasText: /^Routine done:/ })).toBeVisible({ timeout: 20_000 })
    await run(quiet)
    await run(quiet)
    await expect(lines).toHaveText([/^Routine · Scout\s*\(3\)$/, 'Routine · Digest', /^Routine · Scout\s*\(2\)$/])

    await lines.first().click()
    await expect(page.locator('.routine-editor')).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
