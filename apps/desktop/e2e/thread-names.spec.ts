import { test, expect, type Locator, type Page } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, frames, openPage, setViewport, sidePanel, useEnglish, withPrefs, workAgent } from './sandbox.ts'

useEnglish()

// Who is who in a conversation (docs/features/conversations.md#who-is-who): a thread goes by its title under its bot's
// avatar, over what it says, in the page's title and on its tab. `chatCall` sends as the thread, as its agent would.

interface Row { id: string; title: string; status: string; thread: string }

async function makeBot(page: Page, name: string, avatarColor: string) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, avatarColor, backend: 'custom', command: `${fixtureCommand(workAgent)} modes steer`, connectors: [], skills: [], notify: false,
  })
  await api(page, 'updateBot', { id: bot.id, mode: 'bypassPermissions' })
  return bot.id
}

async function working(page: Page, botId: string, title: string) {
  const row = async () => (await api<{ bot: { work: Row[] } }>(page, 'updateBot', { id: botId })).bot.work.find((t) => t.title === title)
  await api(page, 'send', { botId, text: `ADD ${title}|HOLD:on` })
  await expect.poll(async () => (await row())?.status, { timeout: 40_000 }).toBe('working')
  return (await row())!
}

const ask = (page: Page, from: Row, to: string, text: string) =>
  api(page, 'chatCall', { botId: from.thread, name: 'send_message', arguments: { to, text } })

/** Opens the conversation of `thread` whose capsule names `other`, beside the thread's page, and answers its side chat.
 * `sibling`: the other is a thread of the same bot, whose capsule has a thread's mark and not that bot's. */
async function openTalk(page: Page, thread: string, other: string, sibling = false): Promise<Locator> {
  await openPage(page, 'Threads')
  await page.locator(`[data-thread-row="${thread}"]`).click()
  const capsule = page.locator('.detail:not([hidden]) .conversation-capsule:not(.side-panel *)', { hasText: other }).last()
  // It answers from an agent process of its own: 2 s, and past 20 s on a loaded Mac.
  await expect(capsule).toContainText('Answered', { timeout: 60_000 })
  await expect(capsule.locator('.party-mark')).toHaveCount(sibling ? 0 : 1)
  await capsule.click()
  return sidePanel(page).locator('.side-chat').filter({ visible: true })
}

const sides = (talk: Locator) => talk.locator('.conversation-sides > .hstack')
const speaker = (talk: Locator, title: string) => talk.locator('.author-label', { hasText: title }).first()
const color = (label: Locator) => label.locator('[style*="color"]').first().evaluate((el) => getComputedStyle(el).color)

/** Every tab at `width`, its narrowest and its usual one. */
const fixTabs = (page: Page, width: number) => sidePanel(page).evaluate((el, px) => el.querySelectorAll<HTMLElement>('.panel-tab').forEach((t) => {
  Object.assign(t.style, { flex: `0 0 ${px}px`, minWidth: `${px}px`, maxWidth: `${px}px` })
}), width)

test('two threads of one bot, a bot and its thread, and the thread of one bot with another bot are told apart', async () => {
  test.setTimeout(300_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const stamp = String(Date.now()).slice(-6)
  const [owner, reviewer] = [`Lead ${stamp}`, `Reviewer ${stamp}`]
  const first = `Remove the full conversation button from every client ${stamp}`
  const second = `Blur every page header with one shared frame ${stamp}`
  const bots: string[] = []
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 520, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  try {
    await setViewport(cdp, 1500, 860)
    bots.push(await makeBot(page, owner, 'blue'), await makeBot(page, reviewer, 'green'))
    const a = await working(page, bots[0]!, first)
    const b = await working(page, bots[0]!, second)
    await ask(page, a, `thread:${b.id}`, 'which of us changes the title first?')

    // Two threads of one bot: each by its title alone, their bot's avatar once in the title and over each message.
    let talk = await openTalk(page, first, second, true)
    await expect(speaker(talk, first)).toHaveText(first)
    await expect(speaker(talk, second)).toHaveText(second, { timeout: 60_000 })
    await expect(talk.locator('.author-label')).not.toContainText([/From thread/])
    await expect(talk.locator('.conversation-sides .party-mark')).toHaveCount(1)
    await expect(sides(talk).nth(0)).toHaveText(first)
    await expect(sides(talk).nth(1)).toHaveText(second)
    // On one line, with as much room each; the first has the avatar too.
    const [left, right] = [(await sides(talk).nth(0).boundingBox())!, (await sides(talk).nth(1).boundingBox())!]
    expect(Math.abs(left.y + left.height / 2 - right.y - right.height / 2)).toBeLessThan(2)
    expect(Math.abs(left.width - right.width)).toBeLessThan(3)
    // The conversation's tab says what it is about once a side said (the fixture's "Review"), who with until then. The
    // other thread's, opened from it, is under its bot's avatar.
    const tab = (text: string) => sidePanel(page).locator('.panel-tab', { hasText: text })
    await expect(tab('Review')).toHaveCount(1, { timeout: 60_000 })
    await talk.locator('button.thread-name', { hasText: second }).first().click()
    const opened = sidePanel(page).locator('.panel-tab.on')
    await expect(opened).toHaveText(second)
    await expect(opened.locator('.party-mark')).toBeVisible()
    await expect(opened.locator('.panel-tab-name')).toBeVisible()
    for (const width of [112, 132]) {
      await fixTabs(page, width)
      const [own, conversation] = [opened.locator('.panel-tab-name'), tab('Review').locator('.panel-tab-name')]
      for (const name of [own, conversation]) expect((await name.boundingBox())!.width).toBeGreaterThan(40)
      await page.screenshot({ path: test.info().outputPath(`tabs-${width}.png`) })
    }

    // A bot and its own thread: the bot by its name, the thread by its title, one avatar.
    await ask(page, a, `bot:${bots[0]}`, 'which branch?')
    talk = await openTalk(page, first, owner)
    await expect(sides(talk)).toHaveText([owner, first])
    await expect(talk.locator('.conversation-sides .party-mark')).toHaveCount(1)
    await expect(speaker(talk, first)).toHaveText(first)
    await expect(talk.locator('.author-label').filter({ hasText: owner }).first()).toHaveText(owner)
    // The topic falls back to the thread's own title, which its own tab has: this one says who with.
    await expect(tab(`⇄ ${owner}`)).toHaveCount(1)
    await page.screenshot({ path: test.info().outputPath('own.png') })

    for (const width of [112, 132]) {
      await fixTabs(page, width)
      expect((await tab(`⇄ ${owner}`).locator('.panel-tab-name').boundingBox())!.width).toBeGreaterThan(40)
    }

    // A page with two bots: the thread says whose it is, small, after its title, each side under its own bot's avatar.
    await ask(page, a, `bot:${bots[1]}`, 'is it safe?')
    talk = await openTalk(page, first, reviewer)
    await expect(talk.locator('.conversation-sides .party-mark')).toHaveCount(2)
    await expect(speaker(talk, first)).toHaveText(`${first}${owner}`)
    await expect(speaker(talk, reviewer)).toHaveText(reviewer)
    expect(await color(speaker(talk, first))).not.toBe(await color(speaker(talk, reviewer)))
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1500, height: 860, deviceScaleFactor: 2, mobile: false })
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await frames(page, 4)
      await page.screenshot({ path: test.info().outputPath(`two-bots-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await restore()
    await browser.close()
  }
})

test("a title the host hides from the other thread shows nowhere on their page, an app's thread has the app's name", async () => {
  test.setTimeout(180_000)
  const { browser, page } = await attach()
  const stamp = String(Date.now()).slice(-6)
  const [owner, secret, launched] = [`Lead ${stamp}`, `Salary fix ${stamp}`, `Release notes ${stamp}`]
  let botId: string | undefined
  let client: string | undefined
  try {
    // Without every thread's titles (`allThreads`), the app's thread doesn't see this computer's.
    const cursor = await api<{ token: string; client: { id: string; label: string } }>(page, 'mcpClientCreate', { label: `Cursor ${stamp}`, access: 'allow', scopes: ['threads'] })
    client = cursor.client.id
    botId = await makeBot(page, owner, 'blue')
    const { thread } = await api<{ thread: { taskId: string } }>(page, 'agentCall', {
      agent: { kind: 'codex', session: `names-e2e-${stamp}`, process: '1-e2e', cwd: '/work/api' }, mcpToken: cursor.token,
      name: 'thread_launch', arguments: { botId, message: `${launched} HOLD:on`, title: launched, mode: 'bypassPermissions', approval: 'allow' },
    })
    const mine = await working(page, botId, secret)
    await ask(page, mine, `thread:${thread.taskId}`, 'what will you change?')
    const talk = await openTalk(page, secret, launched, true)
    const hidden = talk.locator('.author-label', { hasText: 'From another thread' }).first()
    await expect(hidden).toHaveText(`${owner}From another thread`)
    await expect(hidden.getByRole('button')).toHaveCount(0)
    await expect(speaker(talk, launched)).toContainText(`Cursor ${stamp}`, { timeout: 60_000 })
    await expect(talk.locator('.conversation-sides .party-mark')).toHaveCount(1)
    // In no words, tooltip or label.
    expect(await talk.evaluate((el) => el.outerHTML)).not.toContain('Salary')
    await page.screenshot({ path: test.info().outputPath('hidden.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (client) await api(page, 'mcpClientRevoke', { id: client }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
