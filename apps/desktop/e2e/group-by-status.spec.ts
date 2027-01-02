import { test, expect, type Locator, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { standIn } from './app-model.ts'
import { api, attach, dragRow, echoBot, holdTask, openPage, withPrefs, workBot } from './sandbox.ts'

// A scripted agent that asks before editing a.txt (host/tests/fake_agent.py): its bot needs you.
const asking = join(resolve(__dirname, '../../..'), 'host/tests/fake_agent.py')

/** The Bots list top to bottom: each row's title ("<bot>" or "<bot> · <computer>") with the status heading it is under,
 * and each heading's count beside the rows it heads. */
const placed = (page: Page) => page.locator('[data-section-computer] .roster-label[role=heading], [data-roster-row]').evaluateAll((all) => {
  const rows: { title: string; under: string }[] = []
  const headings: { title: string; count: number; rows: number }[] = []
  for (const element of all) {
    if (element.hasAttribute('data-roster-row')) {
      const heading = headings.at(-1)
      if (heading) heading.rows += 1
      rows.push({ title: element.getAttribute('title') ?? '', under: heading?.title ?? '' })
    } else {
      const [title, count] = [...element.querySelectorAll('span')].map((span) => span.textContent ?? '')
      headings.push({ title: title ?? '', count: Number(count), rows: 0 })
    }
  }
  return { rows, headings }
})

test('Group by status puts the bots under counted headings, drags them only within theirs and keeps the order the user made', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [asks, first, second] = [`Status asks ${stamp}`, `Status idle one ${stamp}`, `Status idle two ${stamp}`]
  const ids: string[] = []
  const restore = await withPrefs(page, { botsByComputer: true, botsByStatus: true, mergedBotOrder: [] })
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: asks, backend: 'custom', command: fixtureCommand(asking), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    ids.push(bot.id)
    for (const name of [first, second]) ids.push((await echoBot(page, name)).id)
    await api(page, 'reorderBots', { ids })
    await api(page, 'send', { botId: bot.id, text: 'go' })
    await openPage(page, 'Bots')

    const mine = [asks, first, second]
    const under = async () => (await placed(page)).rows.filter((row) => mine.includes(row.title))
    // Waiting on its approval card, the bot is under Needs you (the host's `needsYou`); the others are idle.
    await expect.poll(under).toEqual([{ title: asks, under: 'Needs you' }, { title: first, under: 'Idle' }, { title: second, under: 'Idle' }])
    const { headings } = await placed(page)
    for (const heading of headings) expect(heading.count, heading.title).toBe(heading.rows)
    expect(headings.map((heading) => heading.title)).toEqual(['Needs you', 'Unread', 'Working', 'Idle'].filter((title) => headings.some((h) => h.title === title)))

    // Within its group a bot moves; onto another group's it is refused.
    await dragRow(page, first, second)
    await expect.poll(async () => (await under()).map((row) => row.title)).toEqual([asks, second, first])
    await dragRow(page, asks, second)
    await expect.poll(async () => (await under()).map((row) => row.title)).toEqual([asks, second, first])

    // The groups only show: off, the list is the order the user made.
    await withPrefs(page, { botsByStatus: false })
    await expect.poll(async () => (await placed(page)).rows.map((row) => row.title).filter((title) => mine.includes(title))).toEqual([asks, second, first])

    // With Group by computer off, several computers' bots group by status in the one merged list.
    await withPrefs(page, { botsByStatus: true, botsByComputer: false })
    await standIn(page, true)
    await expect.poll(async () => (await placed(page)).rows.filter((row) => row.title.startsWith(asks)).map((row) => row.under)).toEqual(['Needs you', 'Needs you'])
    const merged = await placed(page)
    for (const heading of merged.headings) expect(heading.count, heading.title).toBe(heading.rows)
    expect(merged.rows.filter((row) => row.title.startsWith(first)).map((row) => row.under)).toEqual(['Idle', 'Idle'])
  } finally {
    await standIn(page, false).catch(() => {})
    await restore()
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

/** The size, weight and ink of a heading's words. */
const look = (words: Locator) => words.evaluate((element) => {
  const { fontSize, fontWeight, color } = getComputedStyle(element)
  return { fontSize, fontWeight, color }
})

test('Threads grouped by status: Needs you on top, then each status group counted, every thread once and no Recent', async () => {
  const { browser, page } = await attach()
  const title = `Grouped thread ${Date.now()}`
  const restore = await withPrefs(page, { threadsGroup: 'status', botsByStatus: true })
  let botId: string | undefined
  try {
    const bot = `Status threads ${Date.now()}`
    botId = (await workBot(page, bot)).id
    await holdTask(page, botId, title)
    await openPage(page, 'Bots')
    // As its turn ends the bot moves to another heading, and the one it leaves may go: that one has no look left to read.
    await expect.poll(async () => (await placed(page)).rows.find((row) => row.title === bot)?.under).toBe('Unread')
    const ofBots = await look(page.locator('.roster-label[role=heading] span').first())
    await openPage(page, 'Threads')
    // A thread its bot started, with that status not shown (the default), stands as done.
    const done = page.getByRole('region', { name: 'Done', exact: true })
    await expect(done.locator(`[data-thread-row="${title}"]`)).toBeVisible()
    await expect(page.locator(`[data-thread-row="${title}"]`)).toHaveCount(1)
    await expect(page.getByRole('region', { name: 'Recent', exact: true })).toHaveCount(0)
    // Each status heading counts its rows, and looks as the Bots list's do.
    for (const section of await page.locator('section[aria-label]').filter({ has: page.locator('.thread-label') }).all()) {
      const count = await section.locator('.thread-label > :nth-child(2)').textContent()
      expect(Number(count), await section.getAttribute('aria-label') ?? '').toBe(await section.locator('[data-thread-row]').count())
      expect(await look(section.locator('.thread-label > :first-child'))).toEqual(ofBots)
    }
  } finally {
    await restore()
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
