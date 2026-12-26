import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// The scripted agent that sends what Codync's Pi extension says of a Pi with its MCP support off after each reply,
// while `<name>.toolless` is in its folder (host/tests/fixtures/relay_agent.py).
const relayAgent = resolve(__dirname, '../../../host/tests/fixtures/relay_agent.py')

// #1313: the bot had none of Codync's tools and the chat said nothing.
test('a Pi bot without Codync\'s tools says so once, apart from its replies', async () => {
  const { browser, page } = await attach()
  const name = `Pi tools e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'pi', command: `${fixtureCommand(relayAgent)} primary`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    writeFileSync(join(bot.cwd, 'primary.toolless'), '')
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    const replies = chat.getByText('primary answered', { exact: true })
    const notice = chat.locator('.chat-row.notice', { hasText: 'Pi is running without Codync\'s tools' })

    await api(page, 'send', { botId, text: 'one' })
    await expect(replies).toHaveCount(1, { timeout: 30_000 })
    await expect(notice).toHaveCount(1)
    await expect(notice).toContainText('Turn on mcp under Built-in in pi config')
    await api(page, 'send', { botId, text: 'two' })
    await expect(replies).toHaveCount(2, { timeout: 30_000 })
    await expect(notice).toHaveCount(1)
    await expect(chat.getByText('tools missing')).toHaveCount(0)
    await page.screenshot({ path: 'test-results/pi-tools-missing.png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
