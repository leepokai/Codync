import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { signedOutBot } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, sandbox, standInAgent, useEnglish, workAgent, workBot } from './sandbox.ts'

const relayAgent = resolve(__dirname, '../../../host/tests/fixtures/relay_agent.py')

useEnglish()

type Bot = { backend: string; status?: string; model: string | null; agentStep?: unknown; fallbacks: { backend: string; model: string | null }[] }

test('failed fallback startup does not say that the agent carried on', async () => {
  const { browser, page } = await attach()
  const name = `Fallback start failure e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name,
      backend: 'kimi',
      command: `${fixtureCommand(relayAgent)} primary`,
      connectors: [],
      skills: [],
      notify: false,
      fallbacks: [{ backend: 'codex', command: 'exit 1', model: null, modelOptions: {} }],
    })
    botId = bot.id
    const workspace = join(sandbox().home, 'bots', bot.id, 'workspace')
    writeFileSync(join(workspace, 'primary.signedout'), '')
    await api(page, 'send', { botId, text: 'Try the fallback', clientNonce: `n-${Date.now()}` })

    const history = async () => (await api<{ entries: { kind: string; data: { text?: string; agentSwitch?: unknown } }[] }>(page, 'history', { botId })).entries
    await expect.poll(async () => (await history()).some((entry) => entry.data.text?.startsWith("Couldn't start the agent")), { timeout: 30_000 }).toBe(true)
    const entries = await history()
    expect(entries.some((entry) => entry.data.agentSwitch), 'a failed fallback is not announced as a completed handoff').toBe(false)

    await page.locator('.roster-row', { hasText: name }).click()
    await expect(page.getByText("Couldn't start the agent", { exact: false })).toBeVisible()
    await api(page, 'switchBack', { botId })
    await expect(page.getByText('Kimi Code is selected for the next message.', { exact: true })).toBeVisible()
    expect((await history()).some((entry) => entry.data.agentSwitch)).toBe(false)
    await page.screenshot({ path: 'test-results/fallback-start-failure.png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a successful fallback is announced after its agent answers the prompt', async () => {
  const { browser, page } = await attach()
  const name = `Fallback start success e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await signedOutBot(page, name)
    const history = async () => (await api<{ entries: { data: { text?: string; agentSwitch?: { carried?: string | null } } }[] }>(page, 'history', { botId })).entries
    await expect.poll(async () => (await history()).some((entry) => entry.data.agentSwitch?.carried), { timeout: 30_000 }).toBe(true)
    const change = (await history()).find((entry) => entry.data.agentSwitch)
    expect(change?.data.text).toContain('Codex carried on')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a fallback that rejects the prompt is not announced, and its long error wraps', async () => {
  const { browser, page } = await attach()
  const name = `Fallback prompt rejection e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name,
      backend: 'kimi',
      command: `${fixtureCommand(relayAgent)} primary`,
      connectors: [],
      skills: [],
      notify: false,
      fallbacks: [{ backend: 'codex', command: `${fixtureCommand(relayAgent)} fallback`, model: null, modelOptions: {} }],
    })
    botId = bot.id
    const workspace = join(sandbox().home, 'bots', bot.id, 'workspace')
    writeFileSync(join(workspace, 'primary.signedout'), '')
    const signedAsset = `https://release-assets.githubusercontent.com/github-production-release-asset/${'asset-'.repeat(36)}claude-agent-acp-darwin-arm64.zip?sig=redacted&jwt=redacted`
    writeFileSync(join(workspace, 'fallback.error.json'), JSON.stringify({ code: -32603, message: `Synthetic prompt rejection（合成錯誤，請檢查下載連線）: ${signedAsset}\n診斷結尾仍然可讀。` }))
    await api(page, 'send', { botId, text: 'Try the fallback', clientNonce: `n-${Date.now()}` })

    const history = async () => (await api<{ entries: { kind: string; data: { text?: string; style?: string; agentSwitch?: unknown } }[] }>(page, 'history', { botId })).entries
    await expect.poll(async () => (await history()).some((entry) => entry.data.text?.includes('Synthetic prompt rejection')), { timeout: 30_000 }).toBe(true)
    const entries = await history()
    expect(entries.some((entry) => entry.data.agentSwitch), 'a rejected prompt is not announced as a completed handoff').toBe(false)

    await page.locator('.roster-row', { hasText: name }).click()
    const message = page.locator('.chat-notice-error .selectable')
    await expect(message).toContainText('Synthetic prompt rejection')
    await expect(message).toContainText('診斷結尾仍然可讀。')
    await expect.poll(async () => message.evaluate((element) => element.clientWidth > 0 && element.scrollWidth <= element.clientWidth)).toBe(true)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), 'the chat does not overflow horizontally').toBe(true)
    await page.screenshot({ path: 'test-results/fallback-long-error.png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// The chat's model chip shows the fallback the bot runs on (↪, and the panel's status row), and a model picked there
// makes that agent the bot's own (`setChatModel`): the one it ran on moves to the front of its fallbacks.
test("the message box's model chip shows the fallback in use, and a model picked there becomes the bot's own", async () => {
  const { browser, page } = await attach()
  const name = `Fallback composer e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await signedOutBot(page, name)
    const id = botId
    const current = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot
    await expect.poll(async () => (await current()).status, { timeout: 30_000 }).toBe('idle')
    await page.locator('.roster-row', { hasText: name }).click()
    const chip = page.locator('.composer-dock .thread-option[title="Model"]')
    await expect(chip.locator('.model-picker-mark')).toBeVisible()
    await chip.click()
    const panel = page.locator('.model-picker')
    // The panel is the fallback's: its agent on in the rail, why it is there and the way back, without the bot's own
    // approvals or Fast mode.
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', /^Codex/)
    await expect(panel.locator('.model-picker-status')).toContainText('Using Codex while Kimi Code is signed out')
    await expect(panel.locator('.model-picker-status').getByRole('button', { name: 'Switch back to Kimi Code' })).toBeVisible()
    await expect(panel.locator('.model-picker-permissions')).toHaveCount(0)
    await expect(panel.getByRole('radiogroup', { name: 'Fast mode' })).toHaveCount(0)

    await panel.getByRole('textbox', { name: 'Search models' }).fill('e2e-step-model')
    await panel.getByRole('option', { name: /e2e-step-model/ }).click()
    await expect.poll(async () => (await current()).backend).toBe('codex')
    expect((await current()).model).toBe('e2e-step-model')
    expect((await current()).fallbacks[0]?.backend, 'the agent it ran on heads its fallbacks').toBe('kimi')
    await expect.poll(async () => Boolean((await current()).agentStep), { timeout: 15_000 }).toBe(false)
    await page.keyboard.press('Escape')
    await expect(chip).toContainText('e2e-step-model')
    await expect(chip.locator('.model-picker-mark')).toHaveCount(0)
  } finally {
    // A model panel a failure left open would take the next spec's clicks.
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// Another agent picked in the fallback's panel becomes the bot's own, and the bot moves to it now.
test("another agent picked in the message box on a fallback becomes the bot's own, which it moves to", async () => {
  const { browser, page } = await attach()
  const name = `Fallback switch back e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // The stand-in Devin, signed in on its default login, so its seat is in the panel's rail.
    const devin = await standInAgent(page, 'devin')
    botId = await signedOutBot(page, name)
    const id = botId
    const current = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot
    // An idle bot moves now (a working one on its next turn): the fallback's answer ends first.
    await expect.poll(async () => (await current()).status, { timeout: 15_000 }).toBe('idle')
    await page.locator('.roster-row', { hasText: name }).click()
    const chip = page.locator('.composer-dock .thread-option[title="Model"]')
    await chip.click()
    const panel = page.locator('.model-picker')
    await panel.locator(`.model-picker-agent[aria-label^="${devin.name}"]`).first().click()
    await expect.poll(async () => (await current()).backend).toBe('devin')
    await expect.poll(async () => Boolean((await current()).agentStep), { timeout: 15_000 }).toBe(false)
    expect((await current()).fallbacks.map((f) => f.backend), 'the agent it had moves to the front of its chain').toEqual(['kimi', 'codex'])
    await page.keyboard.press('Escape')
    await chip.click()
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', new RegExp(`^${devin.name}`))
    await expect(panel.locator('.model-picker-status')).toHaveCount(0)
    await page.keyboard.press('Escape')
  } finally {
    // A model panel a failure left open would take the next spec's clicks.
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

type Task = { title: string; status: string; runsOn?: string; pinned?: boolean; fallback?: unknown; model?: { id: string | null } | null }

// A thread on a fallback: its chip shows that step with the way back; a model picked there heads the thread's chain
// (pinned), which Follow the bot gives back to the bot's.
test('a thread on a fallback shows that step in its model chip, a model picked there is its own, and Follow the bot drops it', async () => {
  const { browser, page } = await attach()
  const name = `Fallback thread e2e ${Date.now()}`
  let botId: string | undefined
  try {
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
    expect(Boolean((await task())?.fallback), 'and says it is on a fallback').toBe(true)

    await page.locator('.roster-row', { hasText: name }).click()
    const details = await openDetails(page, 'Details')
    await details.locator('.work-row[data-work-status]', { hasText: 'On a step' }).locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    const chip = thread.locator('.composer-toolbar .thread-option[title="Model"]')
    await expect(chip.locator('.model-picker-mark')).toBeVisible()
    await chip.click()
    const panel = page.locator('.model-picker')
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', /^Codex/)
    await expect(panel.locator('.model-picker-status').getByRole('button', { name: 'Switch back to Kimi Code' })).toBeVisible()
    await panel.getByRole('textbox', { name: 'Search models' }).fill('e2e-thread-step')
    await panel.getByRole('option', { name: /e2e-thread-step/ }).click()
    await expect.poll(async () => (await task())?.model?.id).toBe('e2e-thread-step')
    expect((await task())?.runsOn, 'Codex heads its chain now').toBe('codex')
    expect((await task())?.pinned).toBe(true)
    await expect.poll(async () => Boolean((await task())?.fallback)).toBe(false)
    await expect(chip).toContainText('e2e-thread-step')

    await page.keyboard.press('Escape')
    await chip.click()
    await panel.locator('.model-picker-status').getByRole('button', { name: 'Follow the bot' }).click()
    await expect.poll(async () => Boolean((await task())?.pinned)).toBe(false)
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
