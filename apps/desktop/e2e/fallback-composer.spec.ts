import { test, expect } from '@playwright/test'
import { signedOutBot } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, standInAgent, workAgent, workBot } from './sandbox.ts'

type Bot = { backend: string; status?: string; model: string | null; agentStep?: unknown; fallbacks: { backend: string; model: string | null }[] }

// The chat's model chip shows the fallback the bot runs on, and a model picked there is that step's, not the bot's own.
test("the message box's model chip shows and changes the fallback in use", async () => {
  const { browser, page } = await attach()
  const name = `Fallback composer e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await signedOutBot(page, name)
    const id = botId
    const current = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot
    await page.locator('.roster-row', { hasText: name }).click()
    const chip = page.locator('.composer-dock .thread-option[title="Model"]')
    await chip.click()
    const panel = page.locator('.model-picker')
    // The panel is the fallback's: its agent on in the rail, without the bot's own approvals or Fast mode.
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', /^Codex/)
    await expect(panel.locator('.model-picker-permissions')).toHaveCount(0)
    await expect(panel.getByRole('radiogroup', { name: 'Fast mode' })).toHaveCount(0)

    await panel.getByRole('textbox', { name: 'Search models' }).fill('e2e-step-model')
    await panel.getByRole('option', { name: /e2e-step-model/ }).click()
    await expect.poll(async () => (await current()).fallbacks[0]?.model).toBe('e2e-step-model')
    expect((await current()).model, "the bot's own model stays").toBeNull()
    await page.keyboard.press('Escape')
    await expect(chip).toContainText('e2e-step-model')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// Another agent picked in the fallback's panel becomes the bot's own, and the bot goes back to it (as Switch back).
test("another agent picked in the message box on a fallback becomes the bot's own, which it goes back to", async () => {
  const { browser, page } = await attach()
  const name = `Fallback switch back e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // The stand-in Devin, signed in on its default login, so its seat is in the panel's rail.
    const devin = await standInAgent(page, 'devin')
    botId = await signedOutBot(page, name)
    const id = botId
    const current = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot
    // Switch back moves an idle bot now (a working one on its next turn): the fallback's answer ends first.
    await expect.poll(async () => (await current()).status, { timeout: 15_000 }).toBe('idle')
    await page.locator('.roster-row', { hasText: name }).click()
    const chip = page.locator('.composer-dock .thread-option[title="Model"]')
    await chip.click()
    const panel = page.locator('.model-picker')
    await panel.locator(`.model-picker-agent[aria-label^="${devin.name}"]`).first().click()
    await expect.poll(async () => (await current()).backend).toBe('devin')
    await expect.poll(async () => Boolean((await current()).agentStep), { timeout: 15_000 }).toBe(false)
    expect((await current()).fallbacks[0]?.backend, 'its chain stays').toBe('codex')
    await page.keyboard.press('Escape')
    await chip.click()
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', new RegExp(`^${devin.name}`))
    await page.keyboard.press('Escape')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

type Task = { title: string; status: string; runsOn?: string; model?: { id: string | null } | null }

// A thread on a fallback: its chip shows that step; a model picked is the step's, another agent the thread's own.
test("a thread on a fallback shows that step in its model chip, and another agent picked there takes it back", async () => {
  const { browser, page } = await attach()
  const name = `Fallback thread e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const devin = await standInAgent(page, 'devin')
    // Codex rests from no earlier run: a bot of its own switches back to it.
    const codex = await workBot(page, `Rest codex e2e ${Date.now()}`, 'codex')
    await api(page, 'switchBack', { botId: codex.id })
    await expect.poll(async () => ((await api<{ bot: { resting?: unknown[] } }>(page, 'updateBot', { id: codex.id })).bot.resting ?? []).length).toBe(0)
    await api(page, 'deleteBot', { botId: codex.id })
    // Kimi Code on a command that doesn't start, so its Codex fallback (the scripted agent) does the thread's work.
    const bot = await workBot(page, name, 'kimi')
    botId = bot.id
    const id = bot.id
    await api(page, 'updateBot', { id, command: `${fixtureCommand(workAgent)}-missing`, fallbacks: [{ backend: 'codex', command: fixtureCommand(workAgent), model: null, modelOptions: {} }] })
    const task = async () => (await api<{ bot: { work: Task[] } }>(page, 'updateBot', { id })).bot.work.find((t) => t.title === 'On a step')
    await api(page, 'send', { botId: id, text: 'ADD On a step|hello' })
    await expect.poll(async () => (await task())?.status, { timeout: 30_000 }).toBe('done')
    expect((await task())?.runsOn, 'its row names the step').toBe('codex')

    await page.locator('.roster-row', { hasText: name }).click()
    const details = await openDetails(page, 'Details')
    await details.locator('.work-row[data-work-status]', { hasText: 'On a step' }).locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    const chip = thread.locator('.composer-toolbar .thread-option[title="Model"]')
    await chip.click()
    const panel = page.locator('.model-picker')
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', /^Codex/)
    await panel.getByRole('textbox', { name: 'Search models' }).fill('e2e-thread-step')
    await panel.getByRole('option', { name: /e2e-thread-step/ }).click()
    await expect.poll(async () => (await task())?.model?.id).toBe('e2e-thread-step')
    expect((await task())?.runsOn, 'still on the step').toBe('codex')
    await expect(chip).toContainText('e2e-thread-step')

    await panel.locator(`.model-picker-agent[aria-label^="${devin.name}"]`).first().click()
    await expect.poll(async () => (await task())?.runsOn).toBe('devin')
    await page.keyboard.press('Escape')
    await chip.click()
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', new RegExp(`^${devin.name}`))
    await page.keyboard.press('Escape')
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
