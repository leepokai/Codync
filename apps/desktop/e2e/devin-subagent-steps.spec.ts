import { test, expect, type Locator } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, typeMessage, withPrefs } from './sandbox.ts'

// A scripted agent that shows its subagents' calls as Devin does: no call ever says it ended, only its subagent does.
// Its turn then waits on an approval card (host/tests/fixtures/devin_subagent_agent.py).
const devinAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/devin_subagent_agent.py')

/** Each step's title and how its line ends: a tick, a cross, or the orb of one still running. */
const readSteps = (steps: Locator) => steps.evaluate((el) =>
  [...el.querySelectorAll('[data-symbol="checkmark"], [data-symbol="xmark"], canvas')].map((mark) => {
    const symbol = mark.getAttribute('data-symbol')
    return [mark.parentElement?.textContent, symbol === 'checkmark' ? 'done' : symbol === 'xmark' ? 'failed' : 'running']
  }))

test('a Devin subagent’s steps end with it, while the turn goes on', async () => {
  const { browser, page } = await attach()
  const restorePrefs = await withPrefs(page, { showThinkingDetails: true })
  let botId: string | undefined
  try {
    const name = `Devin subagents e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(devinAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'go')

    // The turn waits on its card: only what really still runs spins.
    const card = page.locator('.permission-card')
    await expect(card).toContainText('cargo build')
    await page.locator('.working .working-toggle').click()
    await expect.poll(() => readSteps(page.locator('.working-steps'))).toEqual([
      ['cargo build', 'running'],
      ['Run subagent', 'done'],
      ['Read notes.txt', 'done'],
      ['ls', 'done'],
      ['Read late.txt', 'done'], // came only after its subagent had ended
      ['Run subagent', 'running'], // the turn's own call, which the script leaves open
      ['Search todo', 'failed'], // its subagent failed
      ['Read again.txt', 'running'], // its subagent, the first one, started again
    ])
    await page.screenshot({ path: test.info().outputPath('waiting.png') })

    // Allowed, the turn ends and takes every step still open with it.
    await card.getByRole('button', { name: 'Allow', exact: true }).click()
    await expect(page.locator('.message.agent', { hasText: 'Done' }).last()).toBeVisible({ timeout: 20_000 })
    await page.getByRole('button', { name: 'Full conversation', exact: true }).click()
    await expect.poll(() => readSteps(page.locator('.trace-content'))).toEqual([
      ['cargo build', 'done'],
      ['Run subagent', 'done'],
      ['Read notes.txt', 'done'],
      ['ls', 'done'],
      ['Read late.txt', 'done'],
      ['Run subagent', 'done'],
      ['Search todo', 'failed'],
      ['Read again.txt', 'done'],
    ])
    await page.screenshot({ path: test.info().outputPath('settled.png') })
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await restorePrefs()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
