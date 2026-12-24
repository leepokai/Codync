import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// A scripted agent with a few words for an answer (host/tests/fixtures/history_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/history_agent.py')

type Watched = Window & { places?: string[] }

// A chat shorter than the window asks its computer for earlier messages as it opens. The line that says so went once
// there were none, and everything under it went up by its height.
test('a short chat stands still as it opens', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const name = `Short chat e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId: bot.id, text: 'Good morning' })
    const row = page.locator('.roster-row', { hasText: name })
    await expect.poll(async () => (await api<{ entries: { data: { final?: boolean } }[] }>(page, 'history', { botId: bot.id, limit: 5 }))
      .entries.some((e) => e.data.final), { timeout: 30_000 }).toBe(true)

    // Loaded anew, the app hasn't asked for this chat's earlier messages yet.
    await page.reload()
    await expect(row).toBeVisible()
    // Every place the messages are drawn at, frame by frame, until the line is gone and for ten frames more.
    await page.evaluate(() => {
      const places: string[] = ((window as Watched).places = [])
      let after = 0
      const look = () => {
        const rows = [...document.querySelectorAll('[role=log] [data-entry-id]')].map((r) => Math.round(r.getBoundingClientRect().y))
        const place = rows.join(' ')
        if (rows.length && places.at(-1) !== place) places.push(place)
        if (rows.length && !document.querySelector('.load-earlier')) after++
        if (after < 10) requestAnimationFrame(look)
        else document.body.dataset.stood = 'yes'
      }
      requestAnimationFrame(look)
    })
    await row.click()
    await expect(page.locator('body')).toHaveAttribute('data-stood', 'yes')
    expect(await page.evaluate(() => (window as Watched).places)).toHaveLength(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
