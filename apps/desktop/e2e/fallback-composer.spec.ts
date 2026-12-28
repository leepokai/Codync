import { test, expect } from '@playwright/test'
import { signedOutBot } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, standInAgent, taskRow, workAgent, workBot } from './sandbox.ts'

type Bot = { backend: string; status?: string; model: string | null; agentStep?: unknown; fallbacks: { backend: string; model: string | null }[] }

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
    await page.locator('.roster-row', { hasText: name }).click()
    const chip = page.locator('.composer-dock .thread-option[title="Model"]')
    await expect(chip.locator('.model-picker-mark')).toBeVisible()
    await chip.click()
    const panel = page.locator('.model-picker')
    // The panel is the fallback's: its agent on in the rail, why it is there and the way back; the bot's own approvals
    // show as they are, to change in Settings.
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', /^Codex/)
    // One line: the login it stands in for as its icon (the whole sentence on hover), why in short, and Switch back.
    const status = panel.locator('.model-picker-status')
    await expect(status).toHaveText(/^Signed out\s*Switch back$/)
    await expect(status).toHaveAttribute('title', 'Using Codex while Kimi Code is signed out')
    await expect(status.locator('.model-picker-status-head.resting')).toBeVisible()
    await expect(status.getByRole('button', { name: 'Switch back' })).toBeVisible()
    expect((await status.boundingBox())?.height, 'the row stays one line').toBeLessThan(44)
    const footer = panel.locator('.model-picker-footer.locked')
    await expect(footer).toContainText("The bot's own settings, which its fallbacks follow. Change them in Settings.")
    await expect(footer.locator('.model-picker-permissions.static')).toBeVisible()
    await expect(panel.locator('.model-picker-permissions[aria-haspopup]')).toHaveCount(0)
    await expect(panel.getByRole('radiogroup', { name: 'Fast mode' })).toHaveCount(0)

    await panel.getByRole('combobox', { name: 'Search models' }).fill('e2e-step-model')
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

// Another agent in the fallback's panel shows its models and changes nothing (#1605); a model picked there makes it the
// bot's own, and the bot moves to it now.
test("another agent is only looked at in the message box until one of its models is picked, then becomes the bot's own", async () => {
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
    const seat = panel.locator(`.model-picker-agent[aria-label^="${devin.name}"]`).first()
    await seat.click()
    await expect(seat).toHaveAttribute('aria-pressed', 'true')
    await expect(panel).toContainText(`Pick a model to switch to ${devin.name}`)
    await page.screenshot({ path: test.info().outputPath('looking-at-another-agent.png') })
    await page.keyboard.press('Escape')
    await expect(panel).toHaveCount(0)
    const looked = await current()
    expect(looked.backend, 'looking switches nothing').toBe('kimi')
    expect(Boolean(looked.agentStep), 'and the fallback stays').toBe(true)
    await chip.click()
    await seat.click()
    await panel.getByRole('option').first().click()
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
// (pinned), which Follow the bot gives back to the bot's. Another agent there is only looked at until one of its models is
// picked (#1605).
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
    await taskRow(details, 'On a step').locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    const chip = thread.locator('.composer-toolbar .thread-option[title="Model"]')
    await expect(chip.locator('.model-picker-mark')).toBeVisible()
    await chip.click()
    const panel = page.locator('.model-picker')
    await expect(panel.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', /^Codex/)
    await expect(panel.locator('.model-picker-status').getByRole('button', { name: 'Switch back' })).toBeVisible()
    const devin = await standInAgent(page, 'devin')
    const seat = panel.locator(`.model-picker-agent[aria-label^="${devin.name}"]`).first()
    await seat.click()
    await expect(panel).toContainText(`Pick a model to switch to ${devin.name}`)
    await page.keyboard.press('Escape')
    await expect(panel).toHaveCount(0)
    expect((await task())?.runsOn, 'looking switches nothing').toBe('codex')
    expect(Boolean((await task())?.pinned)).toBe(false)
    await chip.click()
    await panel.getByRole('combobox', { name: 'Search models' }).fill('e2e-thread-step')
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

    await expect(panel, 'Follow the bot closes the panel').toHaveCount(0)
    await chip.click()
    await seat.click()
    await panel.getByRole('option').first().click()
    await expect.poll(async () => (await task())?.runsOn).toBe('devin')
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
