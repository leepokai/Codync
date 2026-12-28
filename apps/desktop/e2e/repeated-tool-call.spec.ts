import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// A scripted agent that sends `tool_call` twice for one running call, as WorkBuddy does: first titled `Bash`, then
// `printf beta`. It then uses the same id for a second call (host/tests/fixtures/repeated_tool_call_agent.py).
const repeatingAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/repeated_tool_call_agent.py')

test('a tool call the agent sends twice is one step that completes', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const name = `Repeated call e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(repeatingAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'go' })

    const answer = page.locator('.message.agent', { hasText: 'done' }).last()
    await expect(answer).toBeVisible({ timeout: 20_000 })
    await answer.locator('.bubble').click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Show what it did' }).click()
    const trace = page.locator('.trace-content')
    await expect(trace.getByText('printf beta', { exact: true })).toHaveCount(1)
    await expect(trace.getByText('printf gamma', { exact: true })).toHaveCount(1)
    // The call's first title is gone with its card, and every step is ticked, none still working.
    await expect(trace.getByText('Bash', { exact: true })).toHaveCount(0)
    await expect(trace.locator('[data-symbol="checkmark"]')).toHaveCount(2)
    await trace.getByText('printf beta', { exact: true }).click()
    await expect(trace.getByText('beta', { exact: true })).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('repeated-tool-call.png') })
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
