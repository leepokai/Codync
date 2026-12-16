import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, openDetails, openPage, rosterRow, setViewport, sidePanel, withPrefs } from './sandbox.ts'

// Each conversation keeps the artifact open over it, as it was left, while the app runs (`store/side-panels.ts`).

const PREFS = { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] }
const shown = (page: Page) => page.locator('.detail:not([hidden])')
const layer = (page: Page) => shown(page).locator('.artifact-layer')
const heading = (page: Page) => layer(page).locator('iframe').contentFrame().locator('h1')
const closeArtifact = (page: Page) => layer(page).getByRole('button', { name: 'Close artifact', exact: true })

async function show(page: Page, name: string) {
  await rosterRow(page, name).click()
  await expect(page.locator('.window-bar-title')).toContainText(name)
}

/** A bot on the scripted agent that publishes `Weekly report` for a message with `make-artifact` and ends with `Done.`. */
async function artifactBot(page: Page, name: string) {
  const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
  })
  return bot.id
}

/** Runs `check` on new bots in a window of 1300 x 800, and deletes them. */
async function withBots(names: string[], check: (page: Page, ids: string[], resize: (width: number) => Promise<void>) => Promise<void>) {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const restore = await withPrefs(page, PREFS)
  const ids: string[] = []
  try {
    await setViewport(cdp, 1300, 800)
    // Only a focused window reads.
    await cdp.send('Emulation.setFocusEmulationEnabled', { enabled: true })
    for (const name of names) ids.push(await artifactBot(page, name))
    await openPage(page, 'Bots')
    await check(page, ids, (width) => setViewport(cdp, width, 800))
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
}

/** Has the bot shown publish its artifact, and opens it from its card. */
async function openArtifact(page: Page, botId: string) {
  await api(page, 'send', { botId, text: 'make-artifact' })
  await shown(page).locator('.artifact-card').last().click()
  await expect(heading(page)).toHaveText('Weekly report')
}

test('a bot keeps its artifact open through another bot, and closed once closed', async ({}, info) => {
  const [a, b] = ['A', 'B'].map((n) => `Kept artifact ${n} ${Date.now()}`) as [string, string]
  await withBots([a, b], async (page, [id]) => {
    await show(page, a)
    await openArtifact(page, id!)
    await show(page, b)
    await expect(layer(page)).toHaveCount(0)

    // Back on A it is there at once, without fading in again.
    const opacities = await rosterRow(page, a).evaluate(async (row: HTMLElement) => {
      row.click()
      const seen = new Set<string>()
      for (const end = performance.now() + 500; performance.now() < end;) {
        await new Promise(requestAnimationFrame)
        const artifact = document.querySelector('.detail:not([hidden]) .artifact-layer')
        if (artifact) seen.add(getComputedStyle(artifact).opacity)
      }
      return [...seen]
    })
    expect(opacities).toEqual(['1'])
    await expect(heading(page)).toHaveText('Weekly report')
    await page.screenshot({ path: info.outputPath('a-still-open.png') })

    // It leaves the keyboard to the list: the arrows pass over A and back to B.
    await show(page, b)
    const toA = await page.locator('.roster-row').evaluateAll((rows, [a, b]) => {
      const at = (name: string) => rows.findIndex((row) => row.textContent!.includes(name))
      return at(a!) < at(b!) ? ['ArrowUp', 'ArrowDown'] : ['ArrowDown', 'ArrowUp']
    }, [a, b])
    await page.keyboard.press(toA[0]!)
    await expect(page.locator('.window-bar-title')).toContainText(a)
    await expect(layer(page)).toBeVisible()
    await page.keyboard.press(toA[1]!)
    await expect(page.locator('.window-bar-title')).toContainText(b)
    await show(page, a)

    // Closed by the user, it stays closed; opened again, it takes the focus as ever.
    await closeArtifact(page).click()
    await show(page, b)
    await show(page, a)
    await expect(shown(page).locator('.artifact-card').last()).toBeVisible()
    await expect(layer(page)).toHaveCount(0)
    await shown(page).locator('.artifact-card').last().click()
    await expect(layer(page)).toBeFocused()
  })
})

test('the artifact and the panel beside it come back together', async ({}, info) => {
  const [a, b] = ['A', 'B'].map((n) => `Artifact panel ${n} ${Date.now()}`) as [string, string]
  await withBots([a, b], async (page, [id]) => {
    await show(page, a)
    await openDetails(page, 'Details')
    await openArtifact(page, id!)
    await show(page, b)
    await expect(sidePanel(page)).toHaveCount(0)
    await show(page, a)
    await expect(sidePanel(page)).toBeVisible()
    await expect(heading(page)).toHaveText('Weekly report')
    const [artifact, panel] = [await layer(page).boundingBox(), await sidePanel(page).boundingBox()]
    expect(artifact!.x + artifact!.width).toBeLessThanOrEqual(panel!.x + 1)
    await page.screenshot({ path: info.outputPath('artifact-and-panel.png') })
  })
})

test('an artifact opened while a narrow window puts the panel away leaves the panel for when there is room', async () => {
  const [a, b] = ['A', 'B'].map((n) => `Artifact narrow ${n} ${Date.now()}`) as [string, string]
  await withBots([a, b], async (page, [id], resize) => {
    await show(page, a)
    await openDetails(page, 'Details')
    await show(page, b)
    await resize(760)
    await show(page, a)
    await expect(sidePanel(page)).toHaveCount(0)
    await openArtifact(page, id!)
    await show(page, b)
    await resize(1300)
    await show(page, a)
    await expect(heading(page)).toHaveText('Weekly report')
    await expect(sidePanel(page)).toBeVisible()
  })
})

test('a reply under the artifact stays unread on coming back, until the artifact closes', async () => {
  const [a, b] = ['A', 'B'].map((n) => `Artifact unread ${n} ${Date.now()}`) as [string, string]
  await withBots([a, b], async (page, [id]) => {
    const dot = rosterRow(page, a).locator('[data-dot="unread"]')
    await show(page, a)
    await openArtifact(page, id!)
    await show(page, b)
    await api(page, 'send', { botId: id, text: 'hello' })
    await expect(dot).toBeVisible({ timeout: 20_000 })
    await show(page, a)
    await expect(layer(page)).toBeVisible()
    // eslint-disable-next-line no-restricted-syntax -- checks that the host does NOT hear it was read within a time
    await page.waitForTimeout(1500)
    await expect(dot).toBeVisible()
    await closeArtifact(page).click()
    await expect(dot).toHaveCount(0)
  })
})

test("each thread keeps its artifact apart from its bot's chat, and a thread shown as a tab keeps none", async () => {
  const name = `Artifact threads ${Date.now()}`
  const [one, two] = [`make-artifact one ${name}`, `make-artifact two ${name}`]
  await withBots([name], async (page, [id]) => {
    for (const text of [one, two]) await api(page, 'startThread', { botId: id, text })
    const showThread = async (title: string) => {
      await animationsDone(page.locator('[data-thread-row]'))
      await page.locator(`[data-thread-row="${title}"]`).click()
      await expect(page.locator('.window-bar-title')).toContainText(title)
    }
    await openPage(page, 'Threads')
    await showThread(one)
    await shown(page).locator('.artifact-card').last().click()
    await expect(heading(page)).toHaveText('Weekly report')
    await showThread(two)
    await expect(shown(page).locator('.artifact-card').last()).toBeVisible()
    await expect(layer(page)).toHaveCount(0)
    await showThread(one)
    await expect(heading(page)).toHaveText('Weekly report')

    // The bot's chat has none open, nor the same thread as a tab of its panel.
    await openPage(page, 'Bots')
    await show(page, name)
    await expect(shown(page).locator('.artifact-card').last()).toBeVisible()
    await expect(layer(page)).toHaveCount(0)
    await openDetails(page, 'Details')
    await sidePanel(page).locator('.work-row', { hasText: one }).first().click()
    await expect(sidePanel(page).locator('.thread-chat .artifact-card').last()).toBeVisible()
    await expect(layer(page)).toHaveCount(0)
  })
})

test("a deleted member's artifact, left open in its group, still shows and closes", async () => {
  const [member, stays] = ['gone', 'stays'].map((n) => `Artifact member ${n} ${Date.now()}`) as [string, string]
  const room = `Artifact room ${Date.now()}`
  await withBots([member, stays], async (page, ids) => {
    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: room, kind: 'group', members: [...ids] })
    const gone = ids[0]!
    ids.push(group.id)
    await show(page, room)
    await api(page, 'send', { botId: group.id, text: `@${member} make-artifact` })
    await shown(page).locator('.artifact-card').last().click()
    await expect(heading(page)).toHaveText('Weekly report')
    await show(page, stays)
    await api(page, 'deleteBot', { botId: gone })
    await expect(rosterRow(page, member)).toHaveCount(0)
    await show(page, room)
    await expect(heading(page)).toHaveText('Weekly report')
    await closeArtifact(page).click()
    await expect(layer(page)).toHaveCount(0)
  })
})
