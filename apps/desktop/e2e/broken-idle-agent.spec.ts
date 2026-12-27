import { test, expect } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow, typeMessage } from './sandbox.ts'

// A scripted agent that breaks once its first session is open: the same process refuses every later one with an internal
// error, and a new process works again. Each start adds a line to `starts` in the bot's folder
// (host/tests/fixtures/broken_idle_agent.py). Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/broken_idle_agent.py')

// An agent kept running between messages can break while it sits idle, its files gone from under it, and would then fail
// every message of a new session until its process is stopped. The host starts it again once and the message goes on.
test('a bot whose idle agent broke answers the first message of a new session', async () => {
  const { browser, page } = await attach()
  const name = `Broken idle agent e2e ${Date.now()}`
  const answers = page.locator('.transcript .message.agent', { hasText: 'pong' })
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const starts = () => readFileSync(join(bot.cwd, 'starts'), 'utf8').trim().split('\n').length
    await rosterRow(page, name).click()
    await typeMessage(page, 'hello')
    await expect(answers).toHaveCount(1, { timeout: 20_000 })
    expect(starts()).toBe(1)

    await typeMessage(page, '/new')
    await expect(page.locator('.transcript .session-divider')).toHaveCount(1)
    await typeMessage(page, 'again')
    await expect(answers).toHaveCount(2, { timeout: 20_000 })
    expect(starts(), 'the broken process was started again once').toBe(2)
    await expect(page.locator('.transcript')).not.toContainText("Couldn't start the agent")
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
