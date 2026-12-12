import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, claudeStatusline, hostApi, setPref, typeMessage } from './sandbox.ts'

// A scripted agent that, for CHAIN, hands the chain on with message_bot to the bot named in handoff.json in the bot's own folder
// (host/tests/fixtures/team_agent.py). Two of them pass it back and forth, past the 8 handoffs that once stopped them,
// until the first one's agent (Claude Code, the scripted agent standing in) nears its usage limit.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')

// A test timeout doesn't wait for the test body's own `finally`: break the chain and reset the brake here first, so a
// failed run can't leave it handing off (or Claude's usage at 95%) while the next specs share the sandbox.
const chainBots: { id: string; cwd: string }[] = []

test.afterEach(async () => {
  for (const bot of chainBots) {
    try { writeFileSync(join(bot.cwd, 'handoff.json'), JSON.stringify({ target: bot.id })) } catch {}
  }
  await claudeStatusline(0).catch(() => {})
  for (const bot of chainBots) {
    await hostApi('stop', { botId: bot.id }, 5_000).catch(() => {})
    await hostApi('deleteBot', { botId: bot.id }, 5_000).catch(() => {})
  }
  chainBots.length = 0
})

test('a chain without the user goes on until its agent nears the usage limit, then leaves a notice whose Continue sends the bot "Continue", once', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    const make = async (name: string, backend: string) => {
      const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
        name: `${name} ${stamp}`, backend, command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
      })
      chainBots.push(bot)
      return bot
    }
    const first = await make('Chain first', 'claude')
    const second = await make('Chain second', 'custom')
    // Each hands on after a moment, as a real agent would: with none the chain outruns what a dev build can draw.
    writeFileSync(join(first.cwd, 'handoff.json'), JSON.stringify({ target: second.id, pause: 0.3 }))
    writeFileSync(join(second.cwd, 'handoff.json'), JSON.stringify({ target: first.id, pause: 0.3 }))

    await page.locator('.roster-row', { hasText: `Chain first ${stamp}` }).click()
    await typeMessage(page, 'CHAIN')
    const transcript = page.locator('.transcript')
    // No hop limit: the chain runs past 8 handoffs each way with no usage reading to stop it.
    const handoffs = async () => (await hostApi<{ entries: { data: { conversation?: unknown } }[] }>('history', { botId: first.id, limit: 200 })).entries.filter((e) => e.data.conversation).length
    await expect.poll(handoffs, { timeout: 90_000 }).toBeGreaterThan(10)
    // Past 90% with the brake off (the default), the chain goes on; turned on, it pauses.
    await claudeStatusline(95)
    const past = await handoffs()
    await expect.poll(handoffs, { timeout: 60_000 }).toBeGreaterThan(past + 4)
    await hostApi('updateBot', { id: first.id, pauseNearLimit: true })
    const notice = transcript.getByText('This work paused because its agent is near its usage limit. Continue to let it go on.')
    await expect(notice).toBeVisible({ timeout: 30_000 })
    const button = transcript.getByRole('button', { name: 'Continue', exact: true })
    await expect(button).toHaveCount(1)
    await button.click()
    // The user's own "Continue" goes to the bot, and the button is gone for good.
    await expect(transcript.locator('.bubble.user', { hasText: /^Continue$/ })).toHaveCount(1)
    await expect(transcript.getByRole('button', { name: 'Continue', exact: true })).toHaveCount(0)
    await expect(notice).toBeVisible()
    // A second press, from a client that still showed the button, is refused and sends nothing.
    const { entries } = await hostApi<{ entries: { id: string; data: { continueChain?: boolean } }[] }>('history', { botId: first.id, limit: 100 })
    const pressed = entries.find((e) => e.data.continueChain === false)
    expect(pressed).toBeDefined()
    await expect(hostApi('continueChain', { entryId: pressed?.id })).rejects.toThrow()
    await expect(transcript.locator('.bubble.user', { hasText: /^Continue$/ })).toHaveCount(1)
  } finally {
    await page.evaluate(() => localStorage.removeItem('appLanguage')).catch(() => {})
    await page.reload().catch(() => {})
    await browser.close()
  }
})
