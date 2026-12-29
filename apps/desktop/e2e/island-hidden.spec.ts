import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, shoot } from './sandbox.ts'

// `LOSE` runs until it is stopped (host/tests/fixtures/busy_after_stop_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/busy_after_stop_agent.py')

type Watched = Window & { hide: (hidden: boolean) => void; heldMode: Promise<string | undefined> }

// With the screen off the page has no frames, and Chromium keeps every element removed with an animation until the
// next one: an island that went on swapping bots ran its page out of memory in one to two hours.
test('the notch island draws nothing while the screen is off, and catches up once it is on', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  const showIsland = (on: boolean) => page.evaluate((shown) => window.codync.island.setEnabled(shown), on)
  try {
    test.skip(!(await page.evaluate(() => window.codync.island.supported)), 'No notch island on Wayland.')
    await showIsland(true)
    const islandPage = () => page.context().pages().find((p) => p.url().includes('island'))
    await expect.poll(() => Boolean(islandPage()), { timeout: 15_000 }).toBe(true)
    const island = islandPage()!.locator('.island')
    await expect(island).toHaveAttribute('data-mode', 'hidden')

    // The sandbox's windows never count as hidden: the page is told it is, as when the screen goes off.
    await islandPage()!.evaluate(() => {
      const w = window as unknown as Watched
      w.hide = (hidden) => {
        Object.defineProperty(document, 'hidden', { value: hidden, configurable: true })
        document.dispatchEvent(new Event('visibilitychange'))
      }
      w.hide(true)
      w.heldMode = new Promise((resolve) => {
        const stop = window.codync.island.onSummary(({ bots }) => {
          if (!bots.some((bot) => bot.status === 'working')) return
          stop()
          // After React has drawn what it was going to draw for this summary.
          requestAnimationFrame(() => resolve(document.querySelector<HTMLElement>('.island')?.dataset.mode))
        })
      })
    })
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: 'Island hidden e2e', backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'LOSE' })
    expect(await islandPage()!.evaluate(() => (window as unknown as Watched).heldMode)).toBe('hidden')

    await islandPage()!.evaluate(() => (window as unknown as Watched).hide(false))
    await expect(island).toHaveAttribute('data-mode', 'compact')
    await shoot(island, test.info().outputPath('shown-again.png'))
  } finally {
    await showIsland(false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
