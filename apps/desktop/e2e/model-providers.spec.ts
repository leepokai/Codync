import { test, expect } from '@playwright/test'
import { api, attach, dropLoginProfile, NO_STAND_INS, standInAgent } from './sandbox.ts'

test.skip(process.platform === 'win32', NO_STAND_INS)

type Bot = { id: string; model?: string | null }

// An agent with models of two providers, one name under both (#1092, #734): each provider heads its own, and the
// closed picker says the provider where the name alone doesn't tell.
test("models of several providers are listed under each provider's name", async () => {
  const { browser, page } = await attach()
  const name = `Model providers e2e ${Date.now()}`
  let botId: string | undefined
  let profileId: string | undefined
  try {
    const agent = await standInAgent(page, 'devin')
    const { loginProfile } = await api<{ loginProfile: { id: string } }>(page, 'addLoginProfile', { backend: agent.id, kind: 'apiKey' })
    profileId = loginProfile.id
    await api(page, 'setLoginProfileKeys', { loginProfile: profileId, vars: { STAND_IN_PROVIDERS: '1' } })
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', { name, backend: agent.id, loginProfile: profileId, connectors: [], skills: [], notify: false })
    botId = bot.id
    const model = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot.model

    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()
    const chip = page.locator('.thread-option[title="Model"]').first()
    await chip.click()
    const panel = page.locator('.model-picker[data-open]')
    const rows = panel.getByRole('option')
    await expect(rows).toHaveCount(4, { timeout: 60_000 })
    // Headings and rows as they read from the top; the rows' own text ends with their shortcut.
    const lines = async () => (await panel.locator('.model-picker-provider, .model-picker-row').allInnerTexts()).map((t) => t.split('\n')[0])
    expect(await lines()).toEqual(['Default · Comet · North', 'North', 'Comet', 'Meteor', 'South', 'Comet'])
    await page.screenshot({ path: 'test-results/model-providers.png' })

    const search = panel.getByRole('combobox', { name: 'Search models' })
    await search.fill('south')
    // What is typed is no listed model's name, so it is offered as a model ID too, last.
    await expect(rows).toHaveCount(2)
    expect(await lines()).toEqual(['South', 'Comet', 'south'])
    await panel.getByRole('option', { name: 'Comet, South' }).click()
    await expect.poll(model).toBe('south/comet')
    await search.fill('')
    await panel.getByRole('option', { name: 'Comet, South' }).and(page.locator('[aria-selected="true"]')).waitFor()
    await page.keyboard.press('Escape')
    await expect(chip).toContainText('Comet · South')

    // One whose name no other provider has goes by it alone.
    await chip.click()
    await panel.getByRole('option', { name: 'Meteor, North' }).click()
    await expect.poll(model).toBe('north/meteor')
    await page.keyboard.press('Escape')
    await expect(chip).toContainText('Meteor')
    await expect(chip).not.toContainText('North')

    // A saved model the list lacks stands before the first provider's heading, not under the last one's.
    await api(page, 'updateBot', { id: bot.id, model: 'gone/nova' })
    await expect(chip).toContainText('gone/nova')
    await chip.click()
    await expect(rows).toHaveCount(5)
    expect((await lines()).slice(1, 3)).toEqual(['gone/nova', 'North'])
    await page.keyboard.press('Escape')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (profileId) await dropLoginProfile(page, profileId)
    await browser.close()
  }
})
