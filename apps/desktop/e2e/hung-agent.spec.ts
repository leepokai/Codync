import { test, expect } from '@playwright/test'
import { rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { agent } from './fallback-bot.ts'
import { api, attach, rosterRow, typeMessage } from './sandbox.ts'

// #1793: an agent that hangs reads nothing more, so a long message fills the pipe to it, and a bot that waited for the
// agent to read it all heard no Stop. That is how every agent is written to on Windows; on macOS and Linux a shim reads
// for the agent (docs/architecture/agent-shim.md), which has to go on.
test('Stop frees a bot whose agent reads nothing any more, and the next message is answered', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Hung agent e2e ${Date.now()}`
  const transcript = page.locator('.transcript')
  const replies = transcript.locator('.message.agent', { hasText: 'primary answered' })
  const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: agent('primary'), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    // The scripted agent hangs for good once it has answered (host/tests/fixtures/relay_agent.py).
    const hung = join(bot.cwd, 'primary.hung')
    writeFileSync(hung, '')
    await rosterRow(page, name).click()
    await typeMessage(page, 'Hello')
    await expect(replies).toHaveCount(1, { timeout: 30_000 })

    // More than a pipe holds (64 KB). The bot is "Thinking…", no longer "Starting…", as the message goes out to its agent.
    await typeMessage(page, 'walnut '.repeat(15_000))
    await expect(page.locator('.working-status')).toContainText('Thinking…')
    await stop.click()
    // The agent gets 15 seconds to end its turn by itself.
    await expect(transcript.getByText('Stopped.', { exact: true })).toBeVisible({ timeout: 40_000 })
    await expect(stop).toHaveCount(0)

    rmSync(hung)
    await typeMessage(page, 'Are you there?')
    await expect(replies).toHaveCount(2, { timeout: 30_000 })
    await page.screenshot({ path: 'test-results/hung-agent-answered.png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
