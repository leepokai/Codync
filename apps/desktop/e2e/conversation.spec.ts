import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, openDetails, sandbox, setPref, setViewport, typeMessage, workBot } from './sandbox.ts'

// A scripted agent that, for `MESSAGE <bot id>|<request>`, asks that bot with send_message.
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
    const history = (await api<{ entries: Entry[] }>(page, 'history', { botId: senderId, limit: 50 })).entries
    conversation = history.find((e) => e.data.conversation)?.data.conversation?.id
    expect(conversation).toBeDefined()
    // The receiver's chat has the row too, named for the sender.
    await page.locator('.roster-row', { hasText: receiver }).click()
    await expect(page.locator('.transcript .conversation-capsule')).toContainText(sender)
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
    // The header stays clickable above the side chat's scrolling transcript.
    await panel.getByRole('button', { name: 'Full conversation', exact: true }).click({ timeout: 5000 })
    const trace = page.locator('.trace-content')
    await expect(trace).toContainText('review the login branch')
    await page.keyboard.press('Escape')
    await expect(trace).toHaveCount(0)
    await expect(panel.locator('.conversation-speaker').first()).toContainText(sender)
    await expect(panel.locator('.conversation-speaker').last()).toContainText(receiver)
    await expect(panel.locator('.round-report').first()).toContainText('Conclusion → ', { timeout: 20_000 })
    await expect(panel.locator('.round-report').first()).toContainText('Same as the message above')
    await page.screenshot({ path: test.info().outputPath('conversation-round.png'), animations: 'disabled' })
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

test('once two bots settle, their capsule is one line that opens at the conclusion, already unfolded, or shows it in place when the conversation is gone', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [sender, receiver] = [`Settle sender ${stamp}`, `Settle receiver ${stamp}`]
  const cdp = await page.context().newCDPSession(page)
  const bots: string[] = []
  let conversation: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    for (const name of [sender, receiver]) bots.push((await workBot(page, name)).id)
    // The side that answers is the one that concludes: its chat has the settled capsule.
    await page.locator('.roster-row', { hasText: receiver }).click()
    await api(page, 'send', { botId: bots[0], text: `MESSAGE ${bots[1]}|REPORTS:40 is the release ready?` })

    // Who, what it was about and how it ended: never the conclusion itself, nor Allow, the normal level.
    const settled = page.locator('.transcript .conversation-settled')
    await expect(settled).toHaveText(`${sender}· Review· Settled`, { timeout: 30_000 })
    const link = settled.locator('.conversation-capsule')
    await expect(link).toHaveAttribute('title', 'Open conversation')
    await page.screenshot({ path: test.info().outputPath('capsule-settled.png'), animations: 'disabled' })

    await link.click()
    const panel = page.locator('.details-panel .side-chat')
    const card = panel.locator('.round-report').first()
    await expect(card.locator('.round-report-title')).toHaveText('Review')
    await expect(card.locator('.round-report-line').first()).toContainText(`Conclusion → ${receiver}`)
    await expect(card.locator('.message-fold').first()).not.toHaveClass(/folded/)
    await expect(card.locator('.message-fold-toggle').first()).toHaveText('Show less')
    // Taller than the panel, it is read from its message's start, clear of the title over the list.
    await expect(card.getByText('Report line 1:')).toBeInViewport()
    await expect(card.getByText('Report line 40:')).not.toBeInViewport()
    const row = (await panel.locator('.chat-row', { has: page.locator('.round-report') }).first().boundingBox())!
    const title = (await panel.locator('.conversation-header').boundingBox())!
    expect(row.y).toBeGreaterThan(title.y + title.height)
    await page.screenshot({ path: test.info().outputPath('conclusion-card.png'), animations: 'disabled' })
    await card.locator('.message-fold-toggle').first().click()
    await expect(card.locator('.message-fold').first()).toHaveClass(/folded/)

    // Asked for again, it is whole again.
    await link.click()
    await expect(card.locator('.message-fold').first()).not.toHaveClass(/folded/)

    // Without the conversation the same capsule still has its conclusion.
    const history = (await api<{ entries: Entry[] }>(page, 'history', { botId: bots[1], limit: 50 })).entries
    conversation = history.find((e) => e.data.conversation)?.data.conversation?.id
    await api(page, 'deleteBot', { botId: conversation })
    await expect(link).toHaveAttribute('aria-expanded', 'false')
    // The whole answer is on screen under the capsule, the chat at its end, with less room left than the card takes: the
    // card is read from its start, its capsule still over it, and closed again the chat is back at its end.
    const chat = page.locator('.transcript-frame', { has: page.locator('.conversation-settled') })
    await expect(chat.locator('.message.agent').getByText('Report line 40:')).toBeVisible()
    await setViewport(cdp, 1100, 2000)
    await chat.locator('.transcript').evaluate((el) => el.scrollTo({ top: el.scrollHeight }))
    const jump = chat.locator('.jump-to-latest')
    await expect(jump).toBeHidden()
    await expect(link).toBeInViewport()
    await link.click()
    await expect(settled.locator('.round-report')).toContainText('Report line 1:')
    await animationsDone(settled)
    await expect(settled.getByText('Report line 1:')).toBeInViewport()
    await expect(link).toBeInViewport()
    await expect(jump).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('conclusion-in-place.png'), animations: 'disabled' })
    await link.click()
    await expect(settled.locator('.round-report')).toBeHidden()
    await expect(jump).toBeHidden()
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    for (const botId of bots) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

test("while a bot answers in a conversation, its Details list the conversation under Threads, called one, and the row opens it", async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [sender, receiver] = [`Row sender ${stamp}`, `Row receiver ${stamp}`]
  const bots: string[] = []
  let conversation: string | undefined
  const release = (botId: string) => writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-row'), '')
  const working = async (botId: string) =>
    (await api<{ bot: { groupChats?: { group: string }[] } }>(page, 'updateBot', { id: botId })).bot.groupChats ?? []
  try {
    for (const name of [sender, receiver]) bots.push((await workBot(page, name)).id)
    const [senderId, receiverId] = bots
    await api(page, 'send', { botId: senderId, text: `MESSAGE ${receiverId}|PAUSE:row review the branch` })
    await expect.poll(async () => (await working(receiverId)).length, { timeout: 30_000 }).toBe(1)
    conversation = (await working(receiverId))[0].group

    await page.locator('.roster-row', { hasText: receiver }).click()
    const details = await openDetails(page, 'Details')
    const row = details.locator('.work-row[data-work-status="working"]', { hasText: '⇄' })
    await expect(row).toContainText(sender)
    // The symbol's label: a title attribute on macOS, the drawing's own <title> elsewhere.
    expect(await row.locator('.work-row-source').evaluate((el) => el.getAttribute('title') ?? el.textContent)).toBe('Conversation')
    await row.locator('.work-row-open').click()
    await expect(page.locator('.details-panel .side-chat .transcript')).toContainText('review the branch')

    release(receiverId)
    await expect.poll(async () => (await working(receiverId)).length, { timeout: 30_000 }).toBe(0)
  } finally {
    if (bots[1]) { try { release(bots[1]) } catch { /* the folder may be gone */ } }
    for (const botId of [...(conversation ? [conversation] : []), ...bots]) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
