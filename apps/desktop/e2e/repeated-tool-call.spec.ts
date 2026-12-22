import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setPref } from './sandbox.ts'

// A scripted agent that sends `tool_call` twice for one running call, as WorkBuddy does: first titled `Bash`, then
// `printf beta`. It then uses the same id for a second call (host/tests/fixtures/repeated_tool_call_agent.py).
const repeatingAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/repeated_tool_call_agent.py')

test('a tool call the agent sends twice is one step that completes', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    await setPref(page, 'showThinkingDetails', true)
    const name = `Repeated call e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(repeatingAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    // `HOLD-TURN` keeps the turn going a few seconds after its calls, so the steps can be read.
    await api(page, 'send', { botId, text: 'HOLD-TURN' })

    const pill = page.locator('.working').first()
    await pill.locator('.working-toggle').click()
    const steps = pill.locator('.working-steps')
    await expect(steps.getByText('printf gamma', { exact: true })).toHaveCount(1)
    await expect(steps.getByText('printf beta', { exact: true })).toHaveCount(1)
    // The call's first title is gone with its card, and every step is ticked, none still working.
    await expect(steps.getByText('Bash', { exact: true })).toHaveCount(0)
    await expect(steps.locator('[data-symbol="checkmark"]')).toHaveCount(2)
    await steps.getByText('printf beta', { exact: true }).click()
    await expect(steps.getByText('beta', { exact: true })).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('repeated-tool-call.png') })
    await expect(page.locator('.message.agent', { hasText: 'done' })).toBeVisible({ timeout: 20_000 })
  } finally {
    await setPref(page, 'showThinkingDetails', false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
