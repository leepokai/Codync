import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setPref, typeMessage } from './sandbox.ts'

// A scripted agent that, for `MESSAGE <bot id>|<request>`, asks that bot with message_bot.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/work_agent.py')

type Entry = { kind: string; data: { text?: string; conversation?: { id: string; status: string } } }

test("a request between bots is a row in the sender's chat that opens their conversation beside it, where the user can write; the list has no row for it", async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const bots: string[] = []
  let conversation: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    const make = async (name: string) => {
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
        name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
      })
      bots.push(bot.id)
      return bot.id
    }
    const sender = `Talk sender ${stamp}`
    const receiver = `Talk receiver ${stamp}`
    const senderId = await make(sender)
    const receiverId = await make(receiver)

    await page.locator('.roster-row', { hasText: sender }).click()
    await typeMessage(page, `MESSAGE ${receiverId}|review the login branch`)
    const link = page.locator('.transcript .conversation-capsule')
    await expect(link).toContainText(receiver, { timeout: 30_000 })
    await expect(link).toContainText('Messaged')
    const history = (await api<{ entries: Entry[] }>(page, 'history', { botId: senderId, limit: 50 })).entries
    conversation = history.find((e) => e.data.conversation)?.data.conversation?.id
    expect(conversation).toBeDefined()
    // The receiver's chat has the row too, named for the sender.
    await page.locator('.roster-row', { hasText: receiver }).click()
    await expect(page.locator('.transcript .conversation-capsule')).toContainText(sender)
    await expect(page.locator('.transcript .conversation-capsule')).toContainText('From')
    await page.locator('.roster-row', { hasText: sender }).click()
    // Not a bot of the list.
    await expect(page.locator('.roster-row', { hasText: '⇄' })).toHaveCount(0)
    // Nor of the search: the receiver is found, their conversation ("<sender> ⇄ <receiver>") isn't.
    await page.locator('aside.sidebar .sidebar-header-action[aria-label="Search"]').click()
    await page.locator('.palette-field input').fill(receiver)
    await expect(page.locator('.palette-row', { hasText: receiver })).toHaveCount(1)
    await expect(page.locator('.palette-row', { hasText: '⇄' })).toHaveCount(0)
    await page.keyboard.press('Escape')
    await expect(page.locator('.palette')).toHaveCount(0)

    await link.click()
    const panel = page.locator('.details-panel .side-chat')
    await expect(panel.locator('.transcript')).toContainText('review the login branch')
    const box = panel.locator('.composer-input')
    await box.fill('also check the session expiry')
    await box.press('Enter')
    await expect(panel.locator('.bubble.user', { hasText: 'also check the session expiry' })).toBeVisible({ timeout: 20_000 })
    await expect.poll(async () => JSON.stringify((await api<{ entries: Entry[] }>(page, 'history', { botId: conversation, limit: 50 })).entries), { timeout: 20_000 })
      .toContain('also check the session expiry')
    // The bots answer it there.
    await expect(panel.locator('.message.agent', { hasText: 'reply:' }).first()).toBeVisible({ timeout: 20_000 })
    // The sender's chat doesn't get it.
    await expect(page.locator('.conversation:not(.side-chat .conversation) .bubble.user', { hasText: 'session expiry' })).toHaveCount(0)
  } finally {
    for (const botId of [...(conversation ? [conversation] : []), ...bots]) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
