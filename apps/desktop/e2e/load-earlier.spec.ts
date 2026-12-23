import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// A scripted agent that answers `Message <n>` with `Reply <n>` (host/tests/fixtures/history_agent.py). Playwright loads
// specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/history_agent.py')

type Entry = { botId: string; kind: string; data: { text?: string; final?: boolean } }

// 59 rows: the page after the newest 40 brings the last 19 saved ones. A page that brings only a few leaves the reader so
// near the top that the computer's comes at once, before the test can see where the saved ones start.
const SENT = 30

/** Whether the saved copy of the chats holds `text` in `botId`'s chat (it keeps each chat's newest 200 entries). */
const saved = (page: Page, botId: string, text: string) => page.evaluate(([botId, text]) => Object.keys(localStorage)
  .filter((k) => k.startsWith('codync-mirror-'))
  .some((k) => (JSON.parse(localStorage.getItem(k)!) as { entries: Entry[] }).entries.some((e) => e.botId === botId && e.data.text === text)), [botId, text] as const)

test('Load earlier keeps the row the reader was at, with older messages above it, through a page from the computer', async () => {
  test.setTimeout(240_000)
  const { browser, page } = await attach()
  const name = `Load earlier e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    // Sent seconds apart, so no time separator splits them: the computer's newest page starts with one that the older
    // page then takes away (#1385). The first message's tool rows put it past the newest 200 entries the chat keeps.
    const replied = (n: number) => expect.poll(async () => {
      const { entries } = await api<{ entries: Entry[] }>(page, 'history', { botId: bot.id, limit: 5 })
      return entries.some((e) => e.data.final && e.data.text === `Reply ${n}`)
    }, { timeout: 60_000 }).toBe(true)
    await api(page, 'send', { botId: bot.id, text: 'Message 1 opens with 250 tool calls' })
    await replied(1)
    // One at a time: messages sent while the bot works are answered in one turn, so a slow computer would have fewer rows.
    for (let n = 2; n <= SENT; n++) {
      await api(page, 'send', { botId: bot.id, text: `Message ${n}` })
      await replied(n)
    }

    // Opened again, the chat starts from its saved newest 200 entries, so the first messages page in from the computer.
    await expect.poll(() => saved(page, bot.id, `Reply ${SENT}`), { timeout: 20_000 }).toBe(true)
    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    const rows = chat.locator('[data-entry-id]')
    const earlier = page.locator('.load-earlier')
    const first = chat.getByText('Message 1 opens with 250 tool calls', { exact: true })
    await expect(rows.last()).toContainText(`Reply ${SENT}`)

    // Reading up to the top pages in earlier rows, the shown ones, then the computer's: each keeps the row that was on
    // top where it was, with older ones above it.
    let ledBySeparator = false
    for (let round = 0; round < 20 && !(await first.count()); round++) {
      await expect(earlier).toBeEnabled()
      // The time separator the computer's page starts with, the row the bug lost (#1385).
      ledBySeparator ||= await rows.first().evaluate((row) => !row.previousElementSibling?.classList.contains('load-earlier'))
      const top = await chat.evaluate((el) => {
        el.scrollTo({ top: 0 })
        const row = el.querySelector('[data-entry-id]')!
        return { id: row.getAttribute('data-entry-id')!, y: row.getBoundingClientRect().y }
      })
      const kept = chat.locator(`[data-entry-id="${top.id}"]`)
      await expect(rows.first()).not.toHaveAttribute('data-entry-id', top.id)
      await expect(kept).toHaveCount(1)
      await expect(kept).toBeInViewport()
      expect(Math.abs((await kept.boundingBox())!.y - top.y)).toBeLessThan(2)
    }
    await expect(first).toHaveCount(1)
    expect(ledBySeparator).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
