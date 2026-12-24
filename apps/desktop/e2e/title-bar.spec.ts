import { test, expect, type CDPSession, type Locator, type Page } from '@playwright/test'
import { resolve } from 'node:path'
import { chatWindowMinWidth } from '../src/shared/chat-layout.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, openPage, rosterRow, setPref, setViewport, sidePanel, withPrefs, workBot } from './sandbox.ts'
import { titleProblems } from './title-layout.ts'

// A title is as long as the user makes it, so every title bar cuts it to the room its buttons leave: at the window's
// narrowest, at the largest text, beside an open panel. A bot's dev server without a port shows its name there, which
// once ran over the buttons (nothing in the title could shrink).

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

/** `bar` holds its title at the window's narrowest and wide open, at the default text size and the largest. It leaves the
 * window wide open, at the default size. */
async function expectFits(page: Page, cdp: CDPSession, what: string, bar?: string) {
  for (const width of [chatWindowMinWidth, WIDE]) for (const text of [12, 18]) {
    await setPref(page, 'conversationFontSize', text)
    await setViewport(cdp, width, 760)
    await expect.poll(() => titleProblems(page, bar), { message: `${what}, ${width} wide at text size ${text}` }).toEqual([])
  }
  await setPref(page, 'conversationFontSize', 12)
}

/** The window's bar over the page shown, its panel closed and open. */
async function expectWindowBarFits(page: Page, cdp: CDPSession, what: string) {
  const panel = sidePanel(page)
  for (const open of [false, true]) {
    if (await panel.isVisible() !== open) await page.locator('.window-bar-end button').last().click()
    // The bar takes its new width at once; only the panel slides.
    await expect(panel).toHaveCount(open ? 1 : 0)
    await expectFits(page, cdp, `${what}, panel ${open ? 'open' : 'closed'}`)
  }
}

/** Whether a line shows to its last letter: a box even a fraction of a pixel short of it ends in "…". */
const whole = (line: Locator) => line.evaluate((el) => {
  const text = document.createRange()
  text.selectNodeContents(el)
  return text.getBoundingClientRect().width <= el.getBoundingClientRect().width + 0.02
})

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
    await expectWindowBarFits(page, cdp, 'a server that failed')
    await rosterRow(page, names.group).click()
    await expect(title).toContainText(names.group)
    await expectWindowBarFits(page, cdp, 'a group')
    await rosterRow(page, names.served).click()
    await expect(title).toContainText(SERVER, { timeout: 30_000 })
    await expectWindowBarFits(page, cdp, 'a server')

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
    const shown = async (bot: string) => [await whole(title.getByText(bot, { exact: true })), await whole(server)]
    await expect(server).toBeVisible({ timeout: 30_000 })
    await expect.poll(() => shown(name)).toEqual([true, true])

    // A longer name as well as larger text: without a Mac's traffic lights the bar has 70 px more, and on Windows the
    // larger text alone still fits.
    await setPref(page, 'conversationFontSize', 18)
    await api(page, 'updateBot', { id: botId, name: `Studio ${name}` })
    await expect(title).toContainText(`Studio ${name}`)
    await expect.poll(() => shown(`Studio ${name}`)).toEqual([true, false])
    await expect(server).toHaveAttribute('title', SERVER)
  })
})

test("a thread's title and status, a conversation's two sides and an artifact's name fit their bars too", async () => {
  test.setTimeout(120_000)
  await inApp({ panelLayout: [{ tabs: ['details'], shown: 'details' }] }, async ({ page, cdp, stamp, made }) => {
    const crew = made((await workBot(page, `Crew ${stamp}`)).id)
    const peer = made((await workBot(page, `${stamp} answers and ${LONG}`)).id)
    const artist = made(await quietBot(page, `Artist ${stamp}`, { command: fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/artifact_agent.py')) }))
    const group = made(await quietBot(page, `${stamp} sends work and ${LONG}`, { kind: 'group', members: [crew] }))
    const task = `A thread that ${LONG}, ${stamp}`
    await api(page, 'send', { botId: group, text: `@Crew ${stamp}\nADD ${task}|HOLD:${stamp}` })
    await api(page, 'send', { botId: artist, text: 'make-artifact' })
    await setViewport(cdp, WIDE, 760)

    // As a page, then as a tab of its bot's panel, which says how it stands on top.
    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="${task}"]`).click({ timeout: 30_000 })
    await expect(page.locator('.window-bar-title')).toContainText('From group')
    await expectWindowBarFits(page, cdp, "a group's thread")
    await openPage(page, 'Bots')
    await rosterRow(page, `Crew ${stamp}`).click()
    const panel = await openDetails(page, 'Details')
    await panel.locator('.work-row', { hasText: task }).first().locator('.work-row-open').click()
    await expect(panel.locator('.thread-chat-status')).toContainText('From group')
    await expectFits(page, cdp, "a thread's tab", '.side-panel .thread-chat-status')

    // The bot asks another: their conversation in the panel, both sides in its title.
    await api(page, 'send', { botId: crew, text: `MESSAGE ${peer}|review the login branch` })
    await page.locator('.transcript .conversation-capsule').first().click({ timeout: 30_000 })
    await expect(panel.locator('.conversation-title').filter({ visible: true })).toContainText(LONG)
    await expectFits(page, cdp, 'a conversation in the panel', '.side-panel .conversation-title')

    // An artifact over its chat, its name between the buttons.
    await rosterRow(page, `Artist ${stamp}`).click()
    await page.locator('.artifact-card').last().click({ timeout: 30_000 })
    const { entries } = await api<{ entries: { data: { artifact?: { id: string } } }[] }>(page, 'history', { botId: artist })
    const named = `A report that ${LONG}`
    await api(page, 'renameArtifact', { botId: artist, artifactId: entries.find((e) => e.data.artifact)!.data.artifact!.id, title: named })
    const layer = page.locator('.artifact-layer')
    await expect(layer.locator('.title-pill')).toHaveText(named)
    await expectFits(page, cdp, 'an artifact', '.artifact-layer .top-chrome')
    await layer.getByRole('button', { name: 'Close artifact', exact: true }).click()
  })
})
