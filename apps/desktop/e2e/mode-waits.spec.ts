import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, typeMessage } from './sandbox.ts'

// A scripted agent whose `WORK` turn runs until it is stopped and says the mode it worked in; a custom command's running
// turn never counts as having taken another mode.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/mode_switch_agent.py')

type Entry = { kind: string; data: { text?: string; final?: boolean; style?: string } }

test('a mode picked while a turn runs shows as waiting, and Stop and apply now goes on with the same work in it', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Mode waits e2e ${Date.now()}`
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(agent), mode: 'default', connectors: [], skills: [], notify: false,
  })
  const history = async () => (await api<{ entries: Entry[] }>(page, 'history', { botId: bot.id })).entries
  try {
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'WORK')
    await expect.poll(async () => (await history()).some((e) => e.kind === 'tool'), { timeout: 40_000 }).toBe(true)
    const chip = page.locator('.composer-dock .thread-option[title="Model"]')
    await chip.click()
    const waits = page.locator('.model-picker .model-picker-mode-waits')
    const permissions = page.locator('.model-picker .model-picker-permissions')
    await expect(permissions).toBeVisible()
    await expect(waits).toHaveCount(0)

    // The turn goes on in Manual, which the control still says, and the pick is named above it (by its id: a
    // custom command has no list of modes before a turn).
    await api(page, 'updateBot', { id: bot.id, mode: 'acceptEdits' })
    await expect(waits).toContainText('acceptEdits applies from the next turn')
    await expect(permissions).toContainText('Manual')
    await page.screenshot({ path: 'test-results/mode-waits.png' })
    await page.keyboard.press('Escape')
    await expect(chip.locator('.model-picker-mark')).toBeVisible()

    await chip.click()
    await waits.getByRole('button', { name: 'Stop and apply now' }).click()
    await expect.poll(async () => (await history()).filter((e) => e.kind === 'agent' && e.data.final).map((e) => e.data.text), { timeout: 40_000 }).toEqual(['finished in acceptEdits'])
    const after = await history()
    expect(after.filter((e) => e.kind === 'user')).toHaveLength(1)
    expect(after.filter((e) => e.kind === 'notice')).toHaveLength(0)
    await expect(chip.locator('.model-picker-mark')).toHaveCount(0)
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await api(page, 'deleteBot', { botId: bot.id }).catch(() => {})
    await browser.close()
  }
})
