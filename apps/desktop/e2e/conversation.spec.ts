import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, openDetails, sandbox, setPref, setViewport, shoot, typeMessage, workBot } from './sandbox.ts'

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
    // Enter in the search opens its first row before anything is typed. Checked while no bot works: an answer reorders it.
    const search = page.locator('aside.sidebar .sidebar-header-action[aria-label="Search"]')
    await search.click()
    await expect(page.locator('.palette-field input')).toBeFocused()
    const first = page.locator('.palette-row').first()
    await expect(first).toHaveAttribute('data-highlighted')
    const title = await first.locator('.truncate').first().textContent()
    await page.keyboard.press('Enter')
    await expect(page.locator('.palette')).toHaveCount(0)
    await expect(page.locator('.title-pill')).toContainText(title!)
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
    await search.click()
    await page.locator('.palette-field input').fill(receiver)
    await expect(page.locator('.palette-row', { hasText: receiver })).toHaveCount(1)
    await expect(page.locator('.palette-row', { hasText: '⇄' })).toHaveCount(0)
    await page.keyboard.press('Escape')
    await expect(page.locator('.palette')).toHaveCount(0)

    await link.click()
    const panel = page.locator('.details-panel .side-chat')
    await expect(panel.locator('.transcript')).toContainText('review the login branch')
    await expect(panel.locator('.conversation-speaker').first()).toContainText(sender)
    await expect(panel.locator('.conversation-speaker').last()).toContainText(receiver, { timeout: 20_000 })
    // The answer went to whoever asked, so nobody takes a conclusion home.
    await expect(panel.locator('.round-report')).toHaveCount(0)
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
    // Its turn's working line is gone too: the rows move while it folds away, and to click one that moves Playwright may
    // scroll the chat up by itself, which then stops following its end.
    await expect(chat.locator('.working')).toHaveCount(0)
    await setViewport(cdp, 1100, 2000)
    await chat.locator('.transcript').evaluate((el) => el.scrollTo({ top: el.scrollHeight }))
    const jump = chat.locator('.jump-to-latest')
    await expect(jump).toBeHidden()
    await expect(link).toBeInViewport()
    await link.click()
    await expect(settled.locator('.round-report')).toContainText('Report line 1:')
    // To its last line: with the page gone, the rest of it is nowhere else.
    await expect(settled.locator('.round-report')).toContainText('Report line 40:')
    await animationsDone(settled)
    await expect(settled.getByText('Report line 1:')).toBeInViewport()
    await expect(link).toBeInViewport()
    await expect(jump).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('conclusion-in-place.png'), animations: 'disabled' })
    await link.click()
    await expect(settled.locator('.round-report')).toBeHidden()
    await expect(jump).toBeHidden()

    // Once it is open, the chat goes on following its end: a narrower window makes the card taller, with nothing opened.
    await link.click()
    // It begins to unfold a few frames after the click. Brought to the end before it is done, the chat stops there again.
    await expect(settled.locator('.reveal')).toHaveClass(/shown/)
    await animationsDone(settled)
    await expect(jump).toBeVisible()
    await chat.locator('.transcript').evaluate((el) => el.scrollTo({ top: el.scrollHeight }))
    await expect(jump).toBeHidden()
    const tall = (await settled.boundingBox())!.height
    await setViewport(cdp, 820, 2000)
    await expect.poll(async () => (await settled.boundingBox())!.height).toBeGreaterThan(tall)
    await animationsDone(chat)
    await expect.poll(() => chat.locator('.transcript').evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(8)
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

test('held to Ask, a settled conversation says so on its capsule, its page and both sides of its one card; in a narrow window what it was about gives way first, then the name', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [sender, receiver] = [`Held sender with a name too long for the line a narrow window has ${stamp}`, `Held receiver ${stamp}`]
  const cdp = await page.context().newCDPSession(page)
  const between = async () =>
    (await api<{ accessRules?: { kind: string; access?: string }[] }>(page, 'networkView', {})).accessRules?.find((g) => g.kind === 'local')?.access
  const before = await between()
  const bots: string[] = []
  let conversation: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    for (const name of [sender, receiver]) {
      // With modes, so the host can hold its turns to Ask.
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
        name, backend: 'custom', command: `${fixtureCommand(agent)} modes`, connectors: [], skills: [], notify: false,
      })
      bots.push(bot.id)
    }
    await api(page, 'setAccessRules', { local: 'ask' })
    await page.locator('.roster-row', { hasText: receiver }).click()
    await api(page, 'send', { botId: bots[0], text: `MESSAGE ${bots[1]}|REPORTS:1 is the release ready?` })
    const link = page.locator('.transcript .conversation-capsule')
    await expect(link).toHaveText(`${sender}· Review· SettledAsk`, { timeout: 30_000 })
    conversation = (await api<{ entries: Entry[] }>(page, 'history', { botId: bots[1], limit: 50 })).entries.find((e) => e.data.conversation)?.data.conversation?.id

    // At the least width a window has: how it ended, the level and the chevron are whole and inside the capsule.
    await setViewport(cdp, 720, 640)
    const line = await link.evaluate((el) => ({
      cut: [...el.children].filter((part) => part.scrollWidth > part.clientWidth + 1).map((part) => part.textContent),
      topic: el.querySelector('.conversation-topic')!.clientWidth,
      outside: [...el.children].filter((part) => part.getBoundingClientRect().right > el.getBoundingClientRect().right).length,
    }))
    expect(line).toEqual({ cut: [sender, '· Review'], topic: 0, outside: 0 })
    await page.screenshot({ path: test.info().outputPath('held-narrow.png'), animations: 'disabled' })

    await setViewport(cdp, 1100, 700)
    await link.click()
    const panel = page.locator('.details-panel .side-chat')
    const header = panel.locator('.conversation-header')
    await expect(header).toHaveText(`${sender}⇄${receiver}Ask`)
    // Both sides settled on one exchange: what it was about once, then each side's conclusion and whose words it was held for.
    const card = panel.locator('.round-report')
    await expect(card).toHaveCount(1)
    await expect(card.locator('.round-report-title')).toHaveText('Review')
    await expect(card.locator('.round-report-line')).toContainText([`Conclusion → ${sender}`, `Conclusion → ${receiver}`])
    await expect(card.locator('.round-report-line')).toContainText([`From ${receiver}, at Ask`, `From ${sender}, at Ask`])
    await page.screenshot({ path: test.info().outputPath('held-page.png'), animations: 'disabled' })
    // Allow, the normal level, is never written out.
    await api(page, 'setAccessRules', { local: 'allow' })
    await expect(header).toHaveText(`${sender}⇄${receiver}`)
  } finally {
    await api(page, 'setAccessRules', { local: before ?? 'allow' }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    for (const botId of [...(conversation ? [conversation] : []), ...bots]) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

test("handed-out work is one line by its task alone, Done or a red Failed; its page has the failure on a red card, and a finished thread's own conclusion as History only", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const name = `Hands out ${Date.now()}`
  let botId: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    botId = (await workBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).click()
    const capsule = (text: string) => page.locator('.transcript .conversation-capsule', { hasText: text })
    const cards = page.locator('.details-panel .side-chat .round-report')

    await api(page, 'send', { botId, text: 'ADD Quiet|SILENT MUTE' })
    await expect(capsule('Quiet')).toHaveText('Quiet· Failed', { timeout: 30_000 })
    await expect(capsule('Quiet')).toHaveClass(/failed/)
    await capsule('Quiet').click()
    await expect(cards).toHaveCount(1)
    await expect(cards.locator('.round-report-line')).toContainText(`FailedConclusion → ${name}`)
    await page.screenshot({ path: test.info().outputPath('failed.png'), animations: 'disabled' })

    await api(page, 'send', { botId, text: 'ADD Ship it|wait for CI' })
    await expect(capsule('Ship it')).toHaveText('Ship it· Done', { timeout: 30_000 })
    // Asked again once it is done, the thread concludes for its own history only; the bot's side for its chat.
    await api(page, 'send', { botId, text: 'TELL Ship it|status please' })
    await expect(capsule('Settled')).toHaveText('Ship it· Review· Settled', { timeout: 30_000 })
    await capsule('Settled').click()
    await expect(cards.filter({ hasText: 'Ship it · History only' })).toContainText('Query history B')
    await expect(cards.last()).toContainText(`Conclusion → ${name}`)
    // What a side said and handed on in the same words stands there once.
    await expect(cards.last()).toContainText('Same as the message above')
    await page.screenshot({ path: test.info().outputPath('history-only.png'), animations: 'disabled' })
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

test("what a bot's side concludes on its thread's question reaches the chat while the thread still works, and the report doesn't bring it again", async () => {
  test.setTimeout(150_000)
  const { browser, page } = await attach()
  const name = `Concludes early ${Date.now()}`
  let botId: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    // `steer`: the thread takes the answer into its running turn, and works on until it is released.
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `${fixtureCommand(agent)} steer`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const capsules = page.locator('.transcript .conversation-capsule')
    // What the side hands its chat beside its answer to the thread (`REPORTS`), which the chat repeats.
    const answer = page.locator('.transcript .message.agent').getByText('Report line 1: nothing blocks the release.', { exact: true })
    const report = page.locator('.transcript .message.agent', { hasText: 'Relayed: Report Ship it' })
    const status = async () => (await api<{ bot: { work: { status: string }[] } }>(page, 'updateBot', { id: botId })).bot.work[0]?.status

    await api(page, 'send', { botId, text: 'ADD Ship it|CHATQ:which branch? REPORTS:1;HOLD:early' })
    // The bot's agent, the thread's and the side session's each start first.
    await expect(answer).toHaveCount(1, { timeout: 45_000 })
    // Its conversation is one capsule there, which goes on saying that the thread works.
    await expect(capsules).toHaveCount(1)
    await expect(capsules.getByRole('img', { name: 'Working' })).toBeVisible()
    expect(await status()).toBe('working')
    await page.screenshot({ path: test.info().outputPath('concluded-while-working.png'), animations: 'disabled' })

    writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'release-early'), '')
    await expect(report).toHaveCount(1, { timeout: 30_000 })
    expect(await status()).toBe('done')
    await expect(answer).toHaveCount(1)
    // The answer's conclusion closed the work's capsule, so the report's has one of its own.
    await expect(capsules).toHaveText([/Ship it.*Done/, /Ship it.*Settled/])
    await expect(capsules.getByRole('img', { name: 'Working' })).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('reported.png'), animations: 'disabled' })
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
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

test('a passed message ends normally and a stopped conversation reads Stopped, neither red Failed', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [sender, passPeer, stopPeer] = [`Pass sender ${stamp}`, `Pass peer ${stamp}`, `Stop peer ${stamp}`]
  const bots: string[] = []
  const conversations: string[] = []
  const working = async (botId: string) =>
    (await api<{ bot: { groupChats?: { group: string }[] } }>(page, 'updateBot', { id: botId })).bot.groupChats ?? []
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    for (const name of [sender, passPeer, stopPeer]) bots.push((await workBot(page, name)).id)
    const [senderId, passId, stopId] = bots
    await page.locator('.roster-row', { hasText: sender }).click()

    // Case 1: recipient passes — ends normally, never red Failed.
    await api(page, 'send', { botId: senderId, text: `MESSAGE ${passId}|PASS FYI no reply needed` })
    const passCapsule = page.locator('.transcript .conversation-capsule', { hasText: passPeer })
    await expect(passCapsule).toBeVisible({ timeout: 30_000 })
    await expect(passCapsule.locator('.thinking-orb')).toHaveCount(0, { timeout: 30_000 })
    await expect(passCapsule).not.toHaveClass(/failed/)
    await expect(passCapsule).not.toContainText('Failed')

    // Case 2: conversation is stopped while the recipient works — quiet Stopped, never red Failed.
    await api(page, 'send', { botId: senderId, text: `MESSAGE ${stopId}|PAUSE:stop hold on` })
    await expect.poll(async () => (await working(stopId)).length, { timeout: 30_000 }).toBe(1)
    const stopConv = (await working(stopId))[0].group
    conversations.push(stopConv)
    await api(page, 'stop', { botId: stopConv })
    const stopCapsule = page.locator('.transcript .conversation-capsule', { hasText: stopPeer })
    await expect(stopCapsule).toContainText('Stopped', { timeout: 30_000 })
    await expect(stopCapsule).not.toHaveClass(/failed/)
    await expect(stopCapsule).not.toContainText('Failed')

    const history = (await api<{ entries: Entry[] }>(page, 'history', { botId: senderId, limit: 50 })).entries
    for (const e of history) {
      const id = e.data.conversation?.id
      if (id && !conversations.includes(id)) conversations.push(id)
    }
    await shoot(page.locator('.transcript-frame').first(), test.info().outputPath('capsule-pass-and-stopped.png'))
  } finally {
    for (const botId of [...conversations, ...bots]) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
