import { test, expect } from '@playwright/test'
import { agents, api, attach, dropLoginProfile, keepPrefs, keyedLogin, openDetails, openPage, rosterRow, setPref, showView, twoMoreAgents } from './sandbox.ts'

type Fallback = { backend: string; model?: string | null }
type Bot = { backend: string; fallbacks: Fallback[]; threadAgent: Fallback | null; threadFallbacks: Fallback[] | null }

// Thread settings: in the Agent card, the bot's threads get an agent and fallbacks of their own, apart from the chat's.
test("Thread settings sets the threads' own agent and fallbacks, keeps them, and turns off", async () => {
  const { browser, page } = await attach()
  const name = `Thread settings e2e ${Date.now()}`
  let botId: string | undefined
  const logins: string[] = []
  try {
    await twoMoreAgents(page, ['kimi', 'codex'], logins)
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'kimi', connectors: [], skills: [], notify: false,
      fallbacks: [{ backend: 'codex', model: null, modelOptions: {} }],
    })
    botId = bot.id
    const saved = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot

    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, 'Settings')
    const threadSettings = panel.getByRole('switch').filter({ hasText: 'Thread settings' })
    const threadsAgent = panel.getByText("Threads' agent", { exact: true }).locator('..')
    await expect(threadSettings).toHaveAttribute('aria-checked', 'false')
    await expect(threadsAgent).toHaveCount(0)

    // On: the threads start on the bot's own agent and fallbacks, saved as the form is.
    await threadSettings.click()
    await expect.poll(async () => (await saved()).threadAgent?.backend).toBe('kimi')
    expect((await saved()).threadFallbacks?.map((f) => f.backend)).toEqual(['codex'])

    // Another agent for the threads, from the model panel's rail; the chat keeps its own.
    await threadsAgent.locator('.model-picker-field').click()
    await page.locator('.model-picker .model-picker-agent[aria-pressed="false"]:not(.model-picker-add)').first().click()
    await page.keyboard.press('Escape')
    await expect.poll(async () => (await saved()).threadAgent?.backend).not.toBe('kimi')
    const picked = await saved()
    expect([picked.backend, picked.fallbacks.map((f) => f.backend)]).toEqual(['kimi', ['codex']])

    // + under Threads' fallbacks adds a step to their chain, not the chat's.
    const before = picked.threadFallbacks?.length ?? 0
    // + offers the agents a step can take; the one picked is added.
    await panel.getByRole('button', { name: 'Add fallback' }).last().click()
    await page.getByRole('menuitem').first().click()
    await expect.poll(async () => (await saved()).threadFallbacks?.length).toBe(before + 1)
    // The new step opens its model panel over the page; it closes as any panel does.
    await page.keyboard.press('Escape')
    const kept = await saved()
    expect(kept.fallbacks.map((f) => f.backend)).toEqual(['codex'])

    // Opened again, the form shows what was kept.
    await showView(panel, 'Details')
    await expect(threadSettings).toHaveCount(0)
    await showView(panel, 'Settings')
    await expect(threadSettings).toHaveAttribute('aria-checked', 'true')
    await expect(threadsAgent).toBeVisible()
    expect((await saved()).threadAgent).toEqual(kept.threadAgent)

    // Off: no threads' agent or chain is kept.
    await threadSettings.click()
    await expect(threadsAgent).toHaveCount(0)
    await expect.poll(async () => (await saved()).threadAgent).toBeNull()
    expect((await saved()).threadFallbacks).toEqual([])
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of logins) await dropLoginProfile(page, id).catch(() => {})
    await browser.close()
  }
})

// A new thread opens with the model picked for the last one, until Thread settings start the bot's threads on another agent.
test("with Thread settings on, a new thread opens on the threads' agent and model, not on the model picked for the last one", async () => {
  const { browser, page } = await attach()
  const name = `New thread's agent e2e ${Date.now()}`
  const restorePrefs = await keepPrefs(page, ['lastNewThread'])
  let botId: string | undefined
  let login: string | undefined
  try {
    const agent = (await agents(page)).find((b) => b.available && b.id !== 'kimi')!
    login = await keyedLogin(page, agent.id, 'E2E key')
    botId = (await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'kimi', connectors: [], skills: [], notify: false })).bot.id
    const computerId = (await rosterRow(page, name).getAttribute('data-roster-row'))!.replace(`/${botId}`, '')
    // As a thread started with the bot on another model than its own leaves it.
    await setPref(page, 'lastNewThread', { ref: { computerId, botId }, setup: { backend: 'kimi', loginProfile: '', model: { id: 'picked-for-the-last', options: {} } } })

    const start = page.locator('.new-thread')
    const model = start.locator('.thread-option[title="Model"]')
    const open = async () => {
      await openPage(page, 'Bots')
      await openPage(page, 'Threads')
      await page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true }).click()
      await expect(start.getByRole('heading', { name: `New thread with ${name}` })).toBeVisible()
    }
    await open()
    await expect(model).toContainText('picked-for-the-last')

    await api(page, 'updateBot', { id: botId, threadAgent: { backend: agent.id, loginProfile: login, model: 'the-threads-own', modelOptions: {} }, threadFallbacks: [] })
    await open()
    await expect(model).toContainText('the-threads-own')
    await model.click()
    await expect(page.locator('.model-picker .model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', `${agent.name} · E2E key`)
    await page.keyboard.press('Escape')
  } finally {
    await restorePrefs()
    await openPage(page, 'Bots').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})
