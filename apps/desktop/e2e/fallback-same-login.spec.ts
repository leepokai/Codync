import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, sandbox } from './sandbox.ts'

// A scripted agent that takes any model and, while `<name>.limit.<model>` is in its folder, reports that model's own
// limit (host/tests/fixtures/relay_agent.py).
const relayAgent = resolve(__dirname, '../../../host/tests/fixtures/relay_agent.py')
const agent = (name: string) => `${fixtureCommand(relayAgent)} ${name}`

type Fallback = { backend: string; loginProfile?: string | null; model?: string | null }
type Bot = { id: string; fallbacks: Fallback[]; agentStep?: { step?: number; model?: string | null } | null }

// A fallback can be the bot's own agent on its own login, on another model (Opus, then Sonnet on one account).
test("+ offers the bot's own login again on another model, and both steps stay", async () => {
  const { browser, page } = await attach()
  const name = `Fallback same login e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: 'kimi', model: 'big', connectors: [], skills: [], notify: false, fallbacks: [],
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    let panel = await openDetails(page, 'Settings')
    await panel.getByRole('button', { name: 'Add fallback' }).click()
    // The head's own login comes right after its other logins (none here), before the other agents (the ACP registry's
    // own Kimi Code among them).
    await page.getByRole('menuitem', { name: 'Kimi Code' }).first().click()
    await page.keyboard.press('Escape')
    const saved = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot.fallbacks
    await expect.poll(async () => (await saved()).map((f) => [f.backend, f.loginProfile ?? null, f.model ?? null]))
      .toEqual([['kimi', null, null]])

    // Reopened, the chain still has the step on the head's login, and + no longer offers that same step.
    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()
    panel = await openDetails(page, 'Settings')
    const rows = panel.locator('.fallback-number').locator('..')
    await expect(rows).toHaveCount(1)
    await expect(rows.first().locator('.model-picker-field')).toContainText('Kimi Code')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// The bot runs its login's default model, so the list of a fallback on that login can't offer it again.
test("a model another step of the login runs is dimmed in a fallback's list", async () => {
  const { browser, page } = await attach()
  const name = `Fallback taken model e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: 'kimi', connectors: [], skills: [], notify: false, fallbacks: [{ backend: 'kimi', model: 'small', modelOptions: {} }],
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, 'Settings')
    await panel.locator('.fallback-row .model-picker-field').click()
    const taken = page.locator('.model-picker-row', { hasText: 'Default' })
    await expect(taken).toHaveAttribute('title', 'Already in this list')
    await expect(taken).toHaveCSS('opacity', '0.45')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// A model's own limit moves the bot to the next model on the same login: that row reads In use and the banner names both models.
// On Factory Droid, a login no other spec rests: a rest is the login's, not the bot's (fallback-banner signs Kimi Code out).
test('a model limit moves to the next model on the same login, In use and named by model', async () => {
  const { browser, page } = await attach()
  const name = `Fallback model step e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: 'droid', command: agent('primary'), model: 'big', connectors: [], skills: [], notify: false,
      fallbacks: [
        { backend: 'droid', command: agent('primary'), model: 'small', modelOptions: {} },
        { backend: 'codex', command: agent('standin'), model: null, modelOptions: {} },
      ],
    })
    botId = bot.id
    expect(bot.fallbacks).toHaveLength(2)
    writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'primary.limit.big'), '')
    await api(page, 'send', { botId: bot.id, text: 'Hello', clientNonce: `n-${Date.now()}` })
    const current = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot
    await expect.poll(async () => (await current()).agentStep?.step ?? null, { timeout: 30_000 }).toBe(1)

    await page.locator('.roster-row', { hasText: name }).click()
    const divider = page.getByRole('log', { name: 'Messages' }).locator('.switch-divider')
    await expect(divider).toContainText(/Factory Droid · big.*Factory Droid · small.*Usage limit · Resets/)
    await expect(divider.locator('.switch-side')).toHaveCount(2)
    const panel = await openDetails(page, 'Settings')
    await expect(panel.getByText(/^Using Factory Droid · small: Factory Droid · big reached its usage limit/)).toBeVisible()
    const rows = panel.locator('.fallback-number').locator('..')
    await expect(rows.nth(0).locator('.fallback-chip')).toHaveText('In use')
    await expect(rows.nth(1).locator('.fallback-chip')).toHaveCount(0)
    // Moved down a place, the step keeps its In use: it's the agent the bot runs on, wherever it sits.
    await panel.locator('.fallback-row').nth(0).focus()
    await page.keyboard.press('Alt+ArrowDown')
    await expect(rows.nth(0).locator('.model-picker-field')).toContainText('Codex')
    await expect(rows.nth(0).locator('.fallback-chip')).toHaveCount(0)
    await expect(rows.nth(1).locator('.fallback-chip')).toHaveText('In use')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
