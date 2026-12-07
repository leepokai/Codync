import { test, expect } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, standInAgent, workAgent } from './sandbox.ts'

type Bot = { backend: string; mode: string; command: string | null }

// A bot on a built-in agent with its own command (set through the API) keeps it when the app saves the bot: a mode
// picked in its settings' model panel sends the bot's own command back, not null (#786).
test("a save from the bot's settings keeps a built-in agent's own command", async () => {
  const { browser, page } = await attach()
  const name = `Own command e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await standInAgent(page, 'devin')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'devin', connectors: [], skills: [], notify: false })
    botId = bot.id
    const id = bot.id
    const command = `${fixtureCommand(workAgent)} extra`
    await api(page, 'updateBot', { id, command })
    const current = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot
    expect((await current()).command).toBe(command)
    const before = (await current()).mode

    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    await page.locator('.details-panel .model-picker-field').click()
    const control = page.locator('.model-picker .model-picker-permissions')
    await control.click()
    const items = page.getByRole('menuitemradio')
    await expect(items.first()).toBeVisible()
    // Any mode other than the bot's current one, so the panel saves the bot.
    await items.filter({ hasNot: page.locator('[aria-checked="true"]') }).and(page.locator('[aria-checked="false"]')).first().click()
    await page.keyboard.press('Escape')
    await expect.poll(async () => (await current()).mode).not.toBe(before)
    expect((await current()).command, "the bot's own command survives the save").toBe(command)
    expect((await current()).backend).toBe('devin')
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
