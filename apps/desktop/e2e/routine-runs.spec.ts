import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { test, expect } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, hostStore, openDetails, openGeneralSettings, openPage, sandbox, setPref, workAgent, workBot } from './sandbox.ts'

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

    // Show routine runs off (Settings → Chat): the runs' lines leave the chat; the reply and "Created routine" stay.
    await page.keyboard.press('Escape')
    await openGeneralSettings(page)
    const toggle = page.getByRole('switch').filter({ hasText: 'Show routine runs' })
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    await expect(page.locator('.bubble', { hasText: /^Routine done:/ })).toBeVisible({ timeout: 20_000 })
    await expect(page.locator('.chat-routine-notice', { hasText: 'Created routine: Scout' })).toBeVisible()
    await expect(lines).toHaveCount(0)
  } finally {
    await page.evaluate(() => localStorage.removeItem('showRoutineRuns')).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

test("a twice-daily routine's runs, hours and days apart, are one counted line under one separator", async () => {
  const { browser, page } = await attach()
  const name = `Routine days e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(workAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'Check in', instruction: 'PASS', triggers: [{ type: 'webhook' }] })
    for (let ran = 1; ran <= 3; ran++) {
      await api(page, 'runRoutine', { botId, id: routine.id })
      await expect.poll(async () => (await api<Listing>(page, 'routines', { botId })).runs.filter((r) => r.status === 'succeeded').length, { timeout: 30_000 }).toBe(ran)
    }
    // As a 2 AM / 5 PM routine leaves them: "Created routine" four days back, then each run 9 h or 15 h after the last.
    hostStore((db) => {
      const ids = (db.prepare('SELECT id FROM entries WHERE bot_id = ? ORDER BY seq').all(botId!) as { id: string }[]).map((r) => r.id)
      let at = Date.now() - 4 * 24 * 3_600_000
      ids.forEach((id, i) => {
        if (i > 0) at += (i % 2 ? 9 : 15) * 3_600_000
        db.prepare('UPDATE entries SET created_at = ?, updated_at = ? WHERE id = ?').run(at, at, id)
      })
    })
    // The app's on-device copy still holds the old times: read the chat from the host again.
    await page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith('codync-mirror-')).forEach((k) => localStorage.removeItem(k)))
    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()
    await expect(page.locator('.chat-routine-notice', { hasText: 'Routine · ' })).toHaveText([/^Routine · Check in\s*\(3\)$/])
    // One separator for "Created routine", one for the line, dated by its latest run.
    await expect(page.locator('.time-separator')).toHaveCount(2)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

test('a routine run that asked another bot says it waits for that bot, and ends with its answer', async () => {
  const { browser, page } = await attach()
  const name = `Run asks e2e ${Date.now()}`
  const bots: string[] = []
  try {
    const peer = (await workBot(page, `Run peer e2e ${Date.now()}`)).id
    bots.push(peer)
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(join(workAgent, '../team_agent.py')), connectors: [], skills: [], notify: false,
    })
    bots.push(bot.id)
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId: bot.id, name: 'Ask round', instruction: `RUN_ASK ${peer} HOLD:ask`, triggers: [{ type: 'webhook' }] })
    await api(page, 'runRoutine', { botId: bot.id, id: routine.id })
    const run = async () => (await api<{ bot: { work: { title: string; status: string; result?: string; awaiting?: string }[] } }>(page, 'updateBot', { id: bot.id })).bot.work.find((t) => t.title === 'Ask round')

    await page.locator('.roster-row', { hasText: name }).click()
    const details = await openDetails(page, 'Details')
    const row = details.locator('.work-row[data-work-status]', { hasText: 'Ask round' })
    await expect(row).toContainText('Waiting for another bot', { timeout: 20_000 })
    expect(await run()).toMatchObject({ status: 'working', awaiting: 'bot' })

    writeFileSync(join(sandbox().home, 'bots', peer, 'workspace', 'release-ask'), '')
    await expect.poll(async () => (await run())?.status, { timeout: 30_000 }).toBe('done')
    expect((await run())?.result).toContain('Result: ')
    await expect(row).not.toContainText('Waiting for another bot')
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
