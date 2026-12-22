import { test, expect, type Page } from '@playwright/test'
import { api, attach, openPage, setViewport, sidePanel, typeMessage, useEnglish, withPrefs, workBot } from './sandbox.ts'

useEnglish()

// A thread named anywhere in a chat or in the panel beside it opens as a tab of that panel, never on the Threads page
// (docs/design/ui-conventions.md, "Threads open beside the user"). host/tests/fixtures/work_agent.py: `CHATQ` asks the
// chat, `PEERQ` another thread, so a chat's row leads to a conversation, that to a thread, and that to the next.

const tabs = (page: Page) => sidePanel(page).locator('.panel-tab').evaluateAll((all) => all.map((t) => t.textContent))
const shownTab = (page: Page) => sidePanel(page).getByRole('tab', { selected: true })
const shownThread = (page: Page) => sidePanel(page).locator('.thread-chat').filter({ visible: true })
const asker = (page: Page, title: string) => sidePanel(page).locator('.side-chat button.asking-thread', { hasText: title }).filter({ visible: true }).first()
const closeShown = (page: Page) => sidePanel(page).locator('.panel-tab.on .panel-tab-close').click()
const onPage = (page: Page, name: string) => expect(page.locator('.nav-rail').getByRole('button', { name, exact: true })).toHaveAttribute('aria-current', 'page')

async function clean(page: Page, bots: string[]) {
  for (const botId of [...bots].reverse()) {
    await api(page, 'stopWork', { botId }).catch(() => {})
    await api(page, 'deleteBot', { botId }).catch(() => {})
  }
  await openPage(page, 'Bots').catch(() => {})
}

test('from a chat, each thread and conversation deeper opens as a tab beside the last, closing goes back, and the page never changes', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const stamp = String(Date.now()).slice(-7)
  const [first, second] = [`Asks ${stamp}`, `Works ${stamp}`]
  const bots: string[] = []
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 460, panelLayout: [{ tabs: ['details', 'memory'], shown: 'details' }] })
  try {
    await setViewport(cdp, 1500, 860)
    const name = `Deep ${stamp}`
    const { id } = await workBot(page, name)
    bots.push(id)
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, `ADD ${second}|HOLD:deep`)
    await expect.poll(async () => (await api<{ bot: { work: { title: string; status: string }[] } }>(page, 'updateBot', { id })).bot.work.find((t) => t.title === second)?.status, { timeout: 30_000 }).toBe('working')
    await typeMessage(page, `ADD ${first}|CHATQ:Keep it?; PEERQ:${second}; HOLD:deep`)

    // The chat's row, its conversation, the thread that asked there.
    await page.locator('.transcript .conversation-capsule', { hasText: first }).first().click({ timeout: 30_000 })
    await asker(page, first).click()
    await expect(shownTab(page)).toHaveText(first)
    await onPage(page, 'Bots')
    // From that thread, its conversation with another, and that one's thread.
    await shownThread(page).locator('.conversation-capsule', { hasText: second }).first().click({ timeout: 30_000 })
    await asker(page, second).click({ timeout: 30_000 })
    await expect(shownTab(page)).toHaveText(second)
    await onPage(page, 'Bots')
    const open = await tabs(page)
    expect(open).toHaveLength(6)
    expect([open[0], open[1], open[3], open[5]]).toEqual(['Details', 'Memory', first, second])
    await page.screenshot({ path: test.info().outputPath('deep.png') })

    // One that is open is shown, not opened twice.
    await shownThread(page).locator('.conversation-capsule', { hasText: first }).first().click()
    await expect(sidePanel(page).locator('.side-chat').filter({ visible: true })).toBeVisible()
    expect(await tabs(page)).toEqual(open)
    await asker(page, second).click()
    expect(await tabs(page)).toEqual(open)

    // In a window too narrow for both the panel covers the chat, and closing it is back in the same chat.
    await setViewport(cdp, 760, 860)
    await expect(shownTab(page)).toHaveText(second)
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await expect(page.locator('.transcript .conversation-capsule', { hasText: first }).first()).toBeVisible()
    await setViewport(cdp, 1500, 860)
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()

    // Closing goes back the way it came, one by one.
    await closeShown(page)
    await expect(shownTab(page)).toHaveText(open[4]!)
    await closeShown(page)
    await expect(shownTab(page)).toHaveText(first)
    await closeShown(page)
    await expect(shownTab(page)).toHaveText(open[2]!)
    expect(await tabs(page)).toEqual(['Details', 'Memory', open[2]])
    await onPage(page, 'Bots')

    // On the Threads page, the list picks what is in the middle; deeper from there opens in that thread's own panel.
    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="${first}"]`).click()
    const middle = page.locator('.detail:not([hidden]) > .thread-chat, .detail:not([hidden]) .thread-chat').first()
    await middle.locator('.conversation-capsule', { hasText: second }).first().click()
    await asker(page, second).click()
    await expect(shownTab(page)).toHaveText(second)
    await expect(middle.locator('.message', { hasText: 'PEERQ' }).first().or(middle.locator('.conversation-capsule').first())).toBeVisible()
    await expect(page.locator('.window-bar .thread-title')).toHaveText(first)
    // The thread in the middle is there already: its name opens no second copy.
    const beside = await tabs(page)
    expect(beside).not.toContain(first)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await clean(page, bots)
    await restore()
    await browser.close()
  }
})

test("another bot's thread, and a group member's, open beside the chat they are named in, and stay with it", async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = String(Date.now()).slice(-7)
  const bots: string[] = []
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 420, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  try {
    const [asks, answers, room] = [`Owner ${stamp}`, `Other ${stamp}`, `Room ${stamp}`]
    const owner = await workBot(page, asks)
    bots.push(owner.id)
    const other = await workBot(page, answers)
    bots.push(other.id)
    const title = `Review ${stamp}`
    await api(page, 'send', { botId: owner.id, text: `ADD ${title}|BOTQ:${other.id} is it safe?; HOLD:deep` })

    // In the other bot's chat: the thread is not this bot's.
    await page.locator('.roster-row', { hasText: answers }).click()
    await page.locator('.transcript .conversation-capsule').first().click({ timeout: 30_000 })
    await asker(page, title).click()
    await expect(shownTab(page)).toHaveText(title)
    await expect(sidePanel(page).locator('.thread-chat')).toBeVisible()
    await onPage(page, 'Bots')
    const beside = await tabs(page)
    // It is that chat's tab: the owner's panel hasn't it, and it is still there on coming back.
    await page.locator('.roster-row', { hasText: asks }).click()
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await expect.poll(() => tabs(page)).toEqual(['Details'])
    await page.locator('.roster-row', { hasText: answers }).click()
    await expect(shownTab(page)).toHaveText(title)
    // Not by the conversation's name: it is what it is about once that is known.
    const again = await tabs(page)
    expect([again.length, again.at(-1)]).toEqual([beside.length, title])

    // A group: its Details hold its bots, the member's thread opens beside them.
    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: room, kind: 'group', members: [owner.id, other.id] })
    bots.push(group.id)
    const task = `Docs ${stamp}`
    await api(page, 'send', { botId: group.id, text: `@${asks}\nADD ${task}|HOLD:deep` })
    await page.locator('.roster-row', { hasText: room }).click()
    await page.locator('.group-task-line', { hasText: task }).click({ timeout: 30_000 })
    await expect(shownTab(page)).toHaveText(task)
    await expect(sidePanel(page).getByText(`From group ${room}`)).toBeVisible()
    await onPage(page, 'Bots')
    expect(await tabs(page)).toEqual(['Details', task])
    await page.screenshot({ path: test.info().outputPath('group.png') })
    await closeShown(page)
    await expect(sidePanel(page).locator('.member-row').first()).toBeVisible()
    await expect(sidePanel(page).locator('.panel-tab')).toHaveCount(0)
  } finally {
    await clean(page, bots)
    await restore()
    await browser.close()
  }
})
