import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, shoot } from './sandbox.ts'

// Answers `pong`, except to `LOSE`, which runs until it is stopped and says nothing (host/tests/fixtures/busy_after_stop_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/busy_after_stop_agent.py')

test('the notch card of a done turn shows its reply, and no older message when it said nothing (#588)', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  const showIsland = (on: boolean) => page.evaluate((shown) => window.codync.island.setEnabled(shown), on)
  try {
    test.skip(!(await page.evaluate(() => window.codync.island.supported)), 'No notch island on Wayland.')
    await showIsland(true)
    const islandPage = () => page.context().pages().find((p) => p.url().includes('island'))
    await expect.poll(() => Boolean(islandPage()), { timeout: 15_000 }).toBe(true)
    const island = islandPage()!.locator('.island')
    // Loaded before the turn starts: it shows a card only for a turn it saw running, and on Windows CI its page took over
    // 2 s to load, longer than the whole turn.
    await expect(island).toHaveAttribute('data-mode', 'hidden')
    const done = islandPage()!.locator('.island[data-mode="finished"] .island-content:not(.leaving) .island-alert-text')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: 'Island reply e2e', backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id

    await api(page, 'send', { botId, text: 'Is it up?' })
    await expect(done).toContainText('is done', { timeout: 20_000 })
    await expect(done.locator('.island-title')).toHaveText('pong')
    await shoot(island, test.info().outputPath('replied.png'))
    await islandPage()!.getByRole('button', { name: 'OK' }).click()
    await expect(done).toHaveCount(0)

    await api(page, 'send', { botId, text: 'LOSE' })
    await expect(island).toHaveAttribute('data-mode', 'compact')
    await api(page, 'stop', { botId })
    await expect(done).toContainText('is done')
    // Read once, while it is up: the card goes by itself after 5 s, and an assertion that waits would then pass.
    const text = await done.innerText()
    await shoot(island, test.info().outputPath('stopped.png'))
    expect(text).not.toMatch(/pong|LOSE/)
  } finally {
    await showIsland(false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
