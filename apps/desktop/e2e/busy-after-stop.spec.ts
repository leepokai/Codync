import { test, expect } from '@playwright/test'
import { existsSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow, typeMessage } from './sandbox.ts'

// A scripted agent that, like Kimi Code 2.11.0, goes on counting a stopped `LOSE` turn as running and refuses every
// later message as busy until a new process reopens the session. Each start adds a line to `starts` in the bot's folder,
// each new session one to `sessions`, each `LOSE` it takes one to `taken` (host/tests/fixtures/busy_after_stop_agent.py).
// Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/busy_after_stop_agent.py')

test('the message after a Stop is answered in the same chat when the agent still counts the stopped turn', async () => {
  const { browser, page } = await attach()
  const name = `Busy after stop e2e ${Date.now()}`
  const answers = page.locator('.transcript .message.agent', { hasText: 'pong' })
  const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const lines = (file: string) => readFileSync(join(bot.cwd, file), 'utf8').trim().split('\n').length
    await rosterRow(page, name).click()
    await typeMessage(page, 'hello')
    await expect(answers).toHaveCount(1, { timeout: 20_000 })

    await typeMessage(page, 'LOSE')
    // A stop before the agent has the message ends the turn's start, and leaves the agent nothing to count.
    await expect.poll(() => existsSync(join(bot.cwd, 'taken'))).toBe(true)
    await stop.click()
    await expect(page.locator('.transcript')).toContainText('Stopped.')
    await expect(stop).toHaveCount(0)

    await typeMessage(page, 'again')
    await expect(answers).toHaveCount(2, { timeout: 20_000 })
    await test.info().attach('answered after the stop', { body: await page.screenshot(), contentType: 'image/png' })
    await expect(page.locator('.transcript')).not.toContainText('another turn is already in progress')
    await expect(page.locator('.transcript .session-divider')).toHaveCount(0)
    expect(lines('starts'), 'the agent was started again once').toBe(2)
    expect(lines('sessions'), 'in the same conversation').toBe(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
