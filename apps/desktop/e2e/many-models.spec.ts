import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, dropLoginProfile, sandbox, signedInAccount, standInAgent, typeMessage } from './sandbox.ts'

test.skip(process.platform === 'win32', 'The stand-in agent is a script: not on Windows.')

const COUNT = 1200

type Catalog = { models: { id: string; options: unknown[]; optionsError?: string }[]; settingsUnread?: number }
type Bot = { id: string; model?: string | null; modelOptions?: Record<string, string> }

// Reading each model's settings takes 0.1 s here: two minutes for all, twice what a list has, so the host stops at 30 s.
test('an agent with over a thousand models lists them all, and one whose settings were not read is picked and answers', async () => {
  test.setTimeout(150_000)
  const { browser, page } = await attach()
  const name = `Many models e2e ${Date.now()}`
  let botId: string | undefined
  let profileId: string | undefined
  try {
    const agent = await standInAgent(page, 'devin')
    const loginProfile = await signedInAccount(page, agent, 'E2E many models', (id) => (profileId = id))
    writeFileSync(join(sandbox().home, 'login-profiles/devin', loginProfile, 'data/devin/many-models'), String(COUNT))
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', { name, backend: agent.id, loginProfile, connectors: [], skills: [], notify: false })
    botId = bot.id
    const saved = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot

    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.thread-option[title="Model"]').first().click()
    const panel = page.locator('.model-picker[data-open]')
    const rows = panel.getByRole('option')
    await expect(rows).toHaveCount(COUNT + 1, { timeout: 60_000 }) // and the agent's default
    const list = await api<Catalog>(page, 'agentModels', { backend: agent.id, loginProfile })
    expect(list.settingsUnread).toBeGreaterThan(0)
    expect(list.models.at(-1)).toMatchObject({ options: [], optionsError: expect.stringContaining('took too long') })

    // One read in time has its effort.
    const search = panel.getByRole('textbox', { name: 'Search models' })
    const effort = panel.getByRole('radiogroup', { name: 'Effort' })
    await search.fill('Variant 1')
    await panel.getByRole('option', { name: /^Variant 1(?!\d)/ }).click()
    await expect.poll(async () => (await saved()).model).toBe('variant-1')
    await expect(effort.getByRole('radio', { name: 'High' })).toHaveAttribute('aria-checked', 'true')

    // The last one wasn't reached: it is picked and saved all the same, with no effort of another model's.
    await search.fill(`Variant ${COUNT - 1}`)
    await rows.click()
    await expect.poll(async () => (await saved()).model).toBe(`variant-${COUNT - 1}`)
    await expect(effort).toHaveCount(0)
    await expect(panel.getByText("Couldn't load model settings: the agent took too long.")).toBeVisible()
    expect((await saved()).modelOptions ?? {}).toEqual({})
    await page.keyboard.press('Escape')
    await expect(page.locator('.thread-option[title="Model"]').first()).toContainText(`Variant ${COUNT - 1}`)

    // The agent starts on it, at its own effort (the session opens on variant-0 at medium).
    await typeMessage(page, 'hi')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText(`Devin stand-in on ${loginProfile}, signed in, variant-${COUNT - 1} at high effort`)).toBeVisible({ timeout: 30_000 })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (profileId) await dropLoginProfile(page, profileId)
    await browser.close()
  }
})
