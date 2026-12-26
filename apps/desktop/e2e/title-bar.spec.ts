import { test, expect, type CDPSession, type Page } from '@playwright/test'
import { chatWindowMinWidth } from '../src/shared/chat-layout.ts'
import { isCut } from '../src/renderer/lib/cut-text.ts'
import { api, attach, rosterRow, setPref, setViewport, sidePanel, withPrefs } from './sandbox.ts'
import { textProblems } from './screenshots/text-fit.ts'

// What the window's bar shows of a bot's dev servers, which only the real app has: a server without a port shows its
// name there, which once ran over the buttons. Every other bar and screen is measured on made-up data by
// screenshots/text-fit.spec.ts.

const SERVER = 'phone-agent-settings sandbox'
const LONG = 'has a name so long that the bar has no room for all of it'
const WIDE = 1300

type App = { page: Page; cdp: CDPSession; stamp: string; made: (botId: string) => string }

/** Runs `check` in the app at the default text size and with `prefs`, then gives the window its size and prefs back and
 * deletes the bots `check` noted with `made`. Their names carry `stamp`, so another run's are never taken for them. */
async function inApp(prefs: Record<string, unknown>, check: (app: App) => Promise<void>) {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const bots: string[] = []
  const restore = await withPrefs(page, { listHidden: false, conversationFontSize: 12, ...prefs })
  try {
    await page.reload()
    await check({ page, cdp, stamp: String(Date.now()).slice(-7), made: (botId) => { bots.push(botId); return botId } })
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    for (const botId of bots.reverse()) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await restore()
    await page.reload().catch(() => {})
    await browser.close()
  }
}

/** A bot whose agent never runs (its servers come through the host's API), unless `more` gives it one that does. */
const quietBot = async (page: Page, name: string, more = {}) =>
  (await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [], notify: false, mode: 'approveAll', ...more })).bot.id

/** Starts a server; the host answers only once it listens or 20 s passed, so nothing waits for that. */
const serve = (page: Page, botId: string, command: string, name = SERVER) =>
  void api(page, 'chatCall', { botId, name: 'start_dev_server', arguments: { command, name } }).catch(() => {})
// sleep-ok: the fixture process runs until the host stops it with its bot
const RUNS = 'python3 -c "import time; time.sleep(3600)"'

/** The window's bar holds its title at the window's narrowest and wide open, at the default text size and the largest, its
 * panel closed and open. It leaves the window wide open, at the default size. */
async function expectFits(page: Page, cdp: CDPSession, what: string) {
  const panel = sidePanel(page)
  for (const open of [false, true]) {
    if (await panel.isVisible() !== open) await page.locator('.window-bar-end button').last().click()
    // The bar takes its new width at once; only the panel slides.
    await expect(panel).toHaveCount(open ? 1 : 0)
    for (const width of [chatWindowMinWidth, WIDE]) for (const text of [12, 18]) {
      await setPref(page, 'conversationFontSize', text)
      await setViewport(cdp, width, 760)
      const message = `${what}, panel ${open ? 'open' : 'closed'}, ${width} wide at text size ${text}`
      await expect.poll(() => textProblems(page, '.window-bar'), { message }).toEqual([])
    }
    await setPref(page, 'conversationFontSize', 12)
  }
}

test('the title keeps off the buttons whatever a bot, its servers or a group are called, in a language of long words', async () => {
  test.setTimeout(120_000)
  await inApp({ appLanguage: 'de' }, async ({ page, cdp, stamp, made }) => {
    const names = { served: `${stamp} serves and ${LONG}`, failed: `${stamp} fails and ${LONG}`, group: `${stamp} gathers and ${LONG}` }
    const served = made(await quietBot(page, names.served))
    const failed = made(await quietBot(page, names.failed))
    made(await quietBot(page, names.group, { kind: 'group', members: [served, failed] }))
    serve(page, served, RUNS)
    serve(page, failed, 'echo no such script&& exit 3')

    const title = page.locator('.title-pill')
    await setViewport(cdp, WIDE, 760)
    await rosterRow(page, names.failed).click()
    await expect(title).toContainText('Start fehlgeschlagen', { timeout: 30_000 })
    await expectFits(page, cdp, 'a server that failed')
    await rosterRow(page, names.group).click()
    await expect(title).toContainText(names.group)
    await expectFits(page, cdp, 'a group')
    await rosterRow(page, names.served).click()
    await expect(title).toContainText(SERVER, { timeout: 30_000 })
    await expectFits(page, cdp, 'a server')

    // The chevron under the pointer is whole even where both texts are cut: they make its room, it gives none.
    const chevron = () => title.locator('.title-pill-chevron').evaluate((el) => el.getBoundingClientRect().width)
    await title.hover()
    await expect(title.locator('.title-pill-chevron')).toHaveCSS('opacity', '1')
    const full = await chevron()
    await setViewport(cdp, chatWindowMinWidth, 760)
    await title.hover()
    await expect.poll(chevron, { message: "the chevron's width at the window's narrowest" }).toBeCloseTo(full, 1)
  })
})

test("a dev server's name is whole while the bar has room, then cut before its bot's, all of it on hover", async () => {
  await inApp({}, async ({ page, cdp, stamp, made }) => {
    const name = `MacBook ${stamp}`
    const botId = made(await quietBot(page, name))
    serve(page, botId, RUNS)
    await setViewport(cdp, chatWindowMinWidth, 760)
    await rosterRow(page, name).click()
    const title = page.locator('.title-pill')
    const server = title.getByText(SERVER, { exact: true })
    const cut = async (bot: string) => [await title.getByText(bot, { exact: true }).evaluate(isCut), await server.evaluate(isCut)]
    await expect(server).toBeVisible({ timeout: 30_000 })
    await expect.poll(() => cut(name)).toEqual([false, false])

    // A longer name as well as larger text: without a Mac's traffic lights the bar has 70 px more, and on Windows the
    // larger text alone still fits.
    await setPref(page, 'conversationFontSize', 18)
    await api(page, 'updateBot', { id: botId, name: `Studio ${name}` })
    await expect(title).toContainText(`Studio ${name}`)
    await expect.poll(() => cut(`Studio ${name}`)).toEqual([false, true])
    await server.hover()
    await expect(server).toHaveAttribute('title', SERVER)
  })
})
