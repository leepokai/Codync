import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setPref } from './sandbox.ts'

// A scripted agent that runs a foreground and a background subagent as Claude's adapter does
// (host/tests/fixtures/subagent_agent.py).
const subagentAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/subagent_agent.py')

test('a subagent’s steps sit under its launch, which says what it cost', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    await setPref(page, 'showThinkingDetails', true)
    const name = `Subagents e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(subagentAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'go' })

    // While it works: the unfolded steps nest each subagent's calls under its launch, in order.
    const pill = page.locator('.working').first()
    await pill.locator('.working-toggle').click()
    const live = pill.locator('.working-steps')
    await expect(live).toContainText('general-purpose · 42.3k tokens · 6 s')
    await expect(live).toContainText('Explore · in background')
    await expect(live.locator('.step-nested')).toHaveText(['ls -la', 'pwd'])
    const order = await live.evaluate((el) => {
      const titles = ['Count files', 'ls -la', 'Print working directory', 'pwd', 'Read notes.md']
      const text = el.textContent ?? ''
      return titles.map((t) => [t, text.indexOf(t)] as const).sort((a, b) => a[1] - b[1]).map(([t]) => t)
    })
    expect(order).toEqual(['Count files', 'ls -la', 'Print working directory', 'pwd', 'Read notes.md'])
    // Handing its report back is the subagent's plumbing, not a step.
    await expect(live).not.toContainText('SubagentHandback')
    await page.screenshot({ path: test.info().outputPath('working-steps.png') })

    // Once it replied, the steps leave with the working line, and the message has Copy beside its other actions.
    const answer = page.locator('.message.agent', { hasText: 'Both subagents are done.' }).last()
    await expect(answer).toBeVisible({ timeout: 20_000 })
    await expect(pill).toHaveCount(0)
    await answer.hover()
    await expect(answer.getByRole('button', { name: 'More message actions' })).toHaveCount(0)
    await expect(answer.getByRole('button', { name: 'Copy', exact: true })).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('message-actions.png') })
  } finally {
    await setPref(page, 'showThinkingDetails', false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
