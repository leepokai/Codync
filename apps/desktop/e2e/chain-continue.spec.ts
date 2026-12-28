import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, claudeStatusline, jsonLines, setPref, typeMessage } from './sandbox.ts'

// A scripted agent that, for CHAIN, hands the chain on with send_message to the bot named in handoff.json in the bot's own folder
// (host/tests/fixtures/team_agent.py). Two of them pass it back and forth, past the 8 handoffs that once stopped them,
// until the first one's agent (Claude Code, the scripted agent standing in) nears its usage limit.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')

test('a chain without the user goes on until its agent nears the usage limit, then leaves a notice whose Continue sends the bot "Continue", once', async () => {
  test.setTimeout(200_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const bots: string[] = []
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    const make = async (name: string, backend: string) => {
      const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
        name: `${name} ${stamp}`, backend, command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
      })
      bots.push(bot.id)
      return bot
    }
    const first = await make('Chain first', 'claude')
    const second = await make('Chain second', 'custom')
    // With no pause between them they write faster than a slow computer draws the window, which still has to answer.
    writeFileSync(join(first.cwd, 'handoff.json'), JSON.stringify({ target: second.id }))
    writeFileSync(join(second.cwd, 'handoff.json'), JSON.stringify({ target: first.id }))

    await page.locator('.roster-row', { hasText: `Chain first ${stamp}` }).click()
    await typeMessage(page, 'CHAIN')
    const transcript = page.locator('.transcript')
    // No hop limit: the chain runs past 8 handoffs each way with no usage reading to stop it.
    // Counted by what the first one's agent was prompted with: the whole chain is one capsule.
    const handoffs = () => jsonLines(join(first.cwd, 'prompts.jsonl')).length
    await expect.poll(handoffs, { timeout: 90_000 }).toBeGreaterThan(10)
    // Past 90% with the brake off (the default), the chain goes on; turned on, it pauses.
    await claudeStatusline(95)
    const past = handoffs()
    await expect.poll(handoffs, { timeout: 60_000 }).toBeGreaterThan(past + 4)
    await api(page, 'updateBot', { id: first.id, pauseNearLimit: true })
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
    const { entries } = await api<{ entries: { id: string; data: { continueChain?: boolean } }[] }>(page, 'history', { botId: first.id, limit: 100 })
    const pressed = entries.find((e) => e.data.continueChain === false)
    expect(pressed).toBeDefined()
    await expect(api(page, 'continueChain', { entryId: pressed?.id })).rejects.toThrow()
    await expect(transcript.locator('.bubble.user', { hasText: /^Continue$/ })).toHaveCount(1)
  } finally {
    await claudeStatusline(0).catch(() => {})
    for (const botId of bots) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
