import { test, expect } from '@playwright/test'
import { resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, typeMessage } from './sandbox.ts'

// Answers each turn at once, one turn per message (host/tests/fixtures/steer_agent.py, `plain`).
const plainAgent = `${fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/steer_agent.py'))} plain 0`

// A message the reader sends pops in (`.row-in`) and the chat comes back down to it, also when they had scrolled up
// (`freshArrivals`, docs/features/chat-messages.md, Motion and scrolling).
test('a message sent while scrolled up pops in at the end', async () => {
  const { browser, page } = await attach()
  const name = `Send motion e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: plainAgent, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    for (let i = 1; i <= 12; i++) await api(page, 'send', { botId, text: `Earlier ${i}\nwith a second line` })
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    await expect(chat.getByText('Earlier 12').first()).toBeVisible({ timeout: 60_000 })

    await chat.hover()
    await page.mouse.wheel(0, -3000)
    await expect(page.locator('.jump-to-latest.shown')).toBeVisible()
    await typeMessage(page, 'sent while scrolled up')
    const row = page.locator('.transcript-content > div', { hasText: 'sent while scrolled up' })
    await expect(row).toHaveClass(/row-in mine/)
    await expect(row).toBeInViewport()
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
