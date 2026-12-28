import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { isCut } from '../src/renderer/lib/cut-text.ts'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, openDetails, sandbox, setPref, setViewport, shoot, shownTalks, typeMessage, workBot } from './sandbox.ts'
import { textProblems } from './screenshots/text-fit.ts'

// A scripted agent that, for `MESSAGE <bot id>|<request>`, asks that bot with send_message.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/work_agent.py')

type Entry = { kind: string; data: { text?: string; conversation?: { id: string; name: string; state: string }; round?: { open: boolean } } }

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
    // One capsule a talk: what came of it is in the same one.
    await expect(link).toHaveText(`${receiver}· Review· Answered`, { timeout: 30_000 })
    // The receiver was only asked: once it is over its chat has the capsule, named for the sender, behind a quiet line.
    await page.locator('.roster-row', { hasText: receiver }).click()
    const more = page.locator('.transcript .fold-line-toggle')
    await expect(more).toHaveText('1 more round')
    await expect(more).toHaveAttribute('aria-expanded', 'false')
    await page.screenshot({ path: test.info().outputPath('more-rounds.png'), animations: 'disabled' })
    await expect(await shownTalks(page.locator('.transcript'), sender)).toHaveText(`${sender}· Review· Answered`)
    await expect(more).toHaveAttribute('aria-expanded', 'true')
    await expect(more).toHaveText('Collapse 1 round')
    await animationsDone(link)
    for (const row of [more, link]) {
      const offset = await row.evaluate((el) => {
        const box = el.getBoundingClientRect()
        const container = el.closest('.chat-row')!.getBoundingClientRect()
        return Math.abs(box.left + box.right - container.left - container.right) / 2
      })
      expect(offset).toBeLessThan(1)
    }
    await more.click()
    await expect(more).toHaveText('1 more round')
    await expect(link).toBeHidden()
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
    await expect(panel.locator('.conversation-speaker', { hasText: receiver })).not.toHaveCount(0)
    // The round begins with how it stands, and what the sender's side handed on is there, with whose chat it went to.
    await expect(panel.locator('.round-divider').first()).toHaveText('ReviewAnswered')
    await expect(panel.locator('.conclusion-card')).toHaveCount(1)
    await expect(panel.locator('.conclusion-card-line')).toHaveText(`→ ${sender}`)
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

test('what came of a talk is one line in a chat, never the words; it opens the page at that round, whose conclusions fold', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [sender, receiver] = [`Settle sender ${stamp}`, `Settle receiver ${stamp}`]
  const bots: string[] = []
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    for (const name of [sender, receiver]) bots.push((await workBot(page, name)).id)
    await page.locator('.roster-row', { hasText: sender }).click()
    await api(page, 'send', { botId: bots[0], text: `MESSAGE ${bots[1]}|REPORTS:40 is the release ready?` })

    // Who, what it was about and how it ended: never the conclusion itself, nor Allow, the normal level.
    const link = page.locator('.transcript .conversation-capsule')
    await expect(link).toHaveText(`${receiver}· Review· Answered`, { timeout: 30_000 })
    await expect(link).toHaveAttribute('title', 'Open conversation')
    await page.screenshot({ path: test.info().outputPath('capsule-answered.png'), animations: 'disabled' })

    await link.click()
    const panel = page.locator('.details-panel .side-chat')
    const divider = panel.locator('.round-divider')
    await expect(divider).toHaveText('ReviewAnswered')
    await expect(divider).toBeInViewport()
    const card = panel.locator('.conclusion-card', { hasText: `→ ${sender}` })
    await expect(card).toHaveCount(1)
    await expect(card.locator('.message-fold')).toHaveClass(/folded/)
    await expect(card.locator('.message-fold-toggle')).toHaveText('Show more')
    await card.scrollIntoViewIfNeeded()
    await page.screenshot({ path: test.info().outputPath('conclusion-folded.png'), animations: 'disabled' })
    await card.locator('.message-fold-toggle').click()
    await expect(card.locator('.message-fold')).not.toHaveClass(/folded/)
    await expect(card.getByText('Report line 40:')).toBeVisible()
    await animationsDone(card)
    await card.locator('.message-fold-toggle').click()
    await expect(card.locator('.message-fold')).toHaveClass(/folded/)

    // Asked again, the next round has a capsule and a divider of its own, which opens the record it began with.
    await api(page, 'send', { botId: bots[0], text: `MESSAGE ${bots[1]}|and the notes?` })
    await expect(link).toHaveText([/Review· Answered$/, /Review· Answered$/], { timeout: 30_000 })
    await link.last().click()
    await expect(divider).toHaveCount(2)
    await expect(divider.last()).toBeInViewport()
    const carried = divider.last().locator('.fold-line-toggle')
    await expect(carried).toHaveText("Carries the last round's record")
    await carried.click()
    await expect(divider.last().locator('.round-record')).toHaveText(['ReviewAnswered'])
    await animationsDone(divider.last())
    await page.screenshot({ path: test.info().outputPath('second-round.png'), animations: 'disabled' })
  } finally {
    for (const botId of bots) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

test('held to Ask, a talk says so on its capsule, its page, its round and each conclusion; in a narrow window what it was about gives way first, then the name', async () => {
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
    await expect(link).toHaveText(`${sender}· Review· AnsweredAsk`, { timeout: 30_000 })
    conversation = (await api<{ entries: Entry[] }>(page, 'history', { botId: bots[1], limit: 50 })).entries.find((e) => e.data.conversation)?.data.conversation?.id

    // At the least width a window has: how it ended, the level and the chevron are whole and inside the capsule.
    await setViewport(cdp, 720, 640)
    const cut: (string | null)[] = []
    for (const part of await link.locator(':scope > *').all()) if (await part.evaluate(isCut)) cut.push(await part.textContent())
    expect(cut).toEqual([sender, '· Review'])
    expect(await textProblems(page, '.transcript .conversation-capsule')).toEqual([])
    await page.screenshot({ path: test.info().outputPath('held-narrow.png'), animations: 'disabled' })

    await setViewport(cdp, 1100, 700)
    await link.click()
    const panel = page.locator('.details-panel .side-chat')
    const header = panel.locator('.conversation-header')
    await expect(header).toHaveText(`${sender}⇄${receiver}Ask`)
    await expect(panel.locator('.round-divider')).toHaveText('ReviewAnsweredAsk')
    await expect(panel.locator('.conclusion-card-line')).toHaveText([`→ ${receiver}Ask`, `→ ${sender}Ask`])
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

test("handed-out work is one line by its task alone, Done or a red Failed, however often its thread is asked again", async () => {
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
    const divider = page.locator('.details-panel .side-chat .round-divider')

    await api(page, 'send', { botId, text: 'ADD Quiet|SILENT MUTE' })
    await expect(capsule('Quiet')).toHaveText('Quiet· Failed', { timeout: 30_000 })
    await expect(capsule('Quiet')).toHaveClass(/failed/)
    await capsule('Quiet').click()
    await expect(divider.first()).toContainText('Failed')
    await page.screenshot({ path: test.info().outputPath('failed.png'), animations: 'disabled' })

    await api(page, 'send', { botId, text: 'ADD Ship it|wait for CI' })
    await expect(capsule('Ship it')).toHaveText('Ship it· Done', { timeout: 30_000 })
    // Once the round that brought its report is over, what it is asked is a talk: a capsule of its own, and the work's
    // stays as it was.
    const talk = (await api<{ entries: Entry[] }>(page, 'history', { botId, limit: 50 })).entries.find((e) => e.data.conversation?.name === 'Ship it')?.data.conversation?.id
    await expect.poll(async () => (await api<{ entries: Entry[] }>(page, 'history', { botId: talk, limit: 50 })).entries.findLast((e) => e.data.round)?.data.round?.open).toBe(false)
    await api(page, 'send', { botId, text: 'TELL Ship it|status please' })
    await expect(capsule('Ship it')).toHaveText(['Ship it· Done', 'Ship it· Review· Answered'], { timeout: 30_000 })
    await capsule('Ship it').last().click()
    await expect(divider.last()).toContainText('ReviewAnswered')
    await expect(page.locator('.details-panel .side-chat .conclusion-card').last()).toContainText('Fork answered once')
    await page.screenshot({ path: test.info().outputPath('asked-again.png'), animations: 'disabled' })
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
    const work = async () => (await api<{ bot: { work: { status: string; thread: string }[] } }>(page, 'updateBot', { id: botId })).bot.work[0]
    const status = async () => (await work())?.status

    await api(page, 'send', { botId, text: 'ADD Ship it|CHATQ:which branch? REPORTS:1;HOLD:early' })
    // The bot's agent, the thread's and the side session's each start first.
    await expect(answer).toHaveCount(1, { timeout: 45_000 })
    // The work has its capsule there, which goes on saying that the thread works, and the question's talk its own.
    await expect(capsules).toHaveText([/Ship it· Waiting$/, /Ship it· Review· Answered$/])
    expect(await status()).toBe('working')
    await page.screenshot({ path: test.info().outputPath('concluded-while-working.png'), animations: 'disabled' })

    // Its running turn has the answer: one that came after it would be what the task ends on.
    const heard = async () => {
      const { entries } = await api<{ entries: { data: { concluded?: boolean } }[] }>(page, 'history', { botId: (await work())!.thread })
      return entries.filter((e) => e.data.concluded).length
    }
    await expect.poll(heard, { timeout: 30_000 }).toBe(1)
    writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'release-early'), '')
    await expect(report).toHaveCount(1, { timeout: 30_000 })
    expect(await status()).toBe('done')
    await expect(answer).toHaveCount(1)
    // The work's capsule moved to the newest place with its report.
    await expect(capsules).toHaveText([/Ship it· Review· Answered$/, /Ship it· Done$/])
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
