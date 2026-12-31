import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, shoot } from './sandbox.ts'

const hostTests = join(resolve(__dirname, '../../..'), 'host/tests')
// `LOSE` runs until it is stopped.
const agent = join(hostTests, 'fixtures/busy_after_stop_agent.py')
// Asks before editing a.txt, then replies with the answer it got.
const askingAgent = join(hostTests, 'fake_agent.py')

type Watched = Window & { heldMode: Promise<string | undefined> }

const showIsland = (page: Page, on: boolean) => page.evaluate((shown) => window.codync.island.setEnabled(shown), on)

/** Turns the island on and returns its page, with nothing to show yet. */
async function openIsland(page: Page): Promise<Page> {
  test.skip(!(await page.evaluate(() => window.codync.island.supported)), 'No notch island on Wayland.')
  await showIsland(page, true)
  const findIsland = () => page.context().pages().find((p) => p.url().includes('island'))
  await expect.poll(() => Boolean(findIsland()), { timeout: 15_000 }).toBe(true)
  const islandPage = findIsland()!
  await expect(islandPage.locator('.island')).toHaveAttribute('data-mode', 'hidden')
  return islandPage
}

/** The sandbox's windows never count as hidden: the page is told it is, as when the screen goes off. */
const hide = (islandPage: Page, hidden: boolean) => islandPage.evaluate((value) => {
  Object.defineProperty(document, 'hidden', { value, configurable: true })
  document.dispatchEvent(new Event('visibilitychange'))
}, hidden)

// With the screen off the page has no frames, and Chromium keeps every element removed with an animation until the
// next one: an island that went on swapping bots ran its page out of memory in one to two hours.
test('the notch island draws nothing while the screen is off, and catches up once it is on', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const islandPage = await openIsland(page)
    const island = islandPage.locator('.island')
    await hide(islandPage, true)
    await islandPage.evaluate(() => {
      (window as unknown as Watched).heldMode = new Promise((resolve) => {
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
    expect(await islandPage.evaluate(() => (window as unknown as Watched).heldMode)).toBe('hidden')

    await hide(islandPage, false)
    await expect(island).toHaveAttribute('data-mode', 'compact')
    await shoot(island, test.info().outputPath('shown-again.png'))
  } finally {
    await showIsland(page, false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('an approval asked for while the screen is off is on the notch island once it is on, and can be answered', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const islandPage = await openIsland(page)
    const island = islandPage.locator('.island')
    await hide(islandPage, true)
    const name = 'Island approval e2e'
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(askingAgent), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'go' })
    await expect(page.locator('.roster-row', { hasText: name })).toContainText('Needs approval')
    await expect(island).toHaveAttribute('data-mode', 'hidden')

    await hide(islandPage, false)
    await expect(island).toHaveAttribute('data-mode', 'approval')
    await shoot(island, test.info().outputPath('approval.png'))
    await island.getByRole('button', { name: 'Reject' }).click()
    // The turn went on with the answer, and the card made way for its reply.
    await expect(island).toHaveAttribute('data-mode', 'finished')
    await shoot(island, test.info().outputPath('answered.png'))
  } finally {
    await showIsland(page, false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
