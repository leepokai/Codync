import { test, expect, type Locator, type Page } from '@playwright/test'
import { animationsDone, api, artifactBot, attach, openDetails, openPage, rosterRow, setViewport, shoot, sidePanel, taskRow, withPrefs } from './sandbox.ts'

// Each conversation keeps the artifact open over it, as it was left, while the app runs (`store/side-panels.ts`).

const PREFS = { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] }
const shown = (page: Page) => page.locator('.detail:not([hidden])')
const layer = (page: Page) => shown(page).locator('.artifact-layer')
const heading = (page: Page) => layer(page).locator('iframe').contentFrame().locator('h1')
const closeArtifact = (page: Page) => layer(page).getByRole('button', { name: 'Close artifact', exact: true })

const twoNames = (label: string) => ['A', 'B'].map((n) => `${label} ${n} ${Date.now()}`) as [string, string]

async function show(page: Page, name: string) {
  await rosterRow(page, name).click()
  await expect(page.locator('.window-bar-title')).toContainText(name)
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
    for (const name of names) ids.push((await artifactBot(page, name)).id)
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

/** How opaque the artifact was over the half second after a click on `opener`: `['1']` when it was there at once. */
const opacitiesAfterClick = (opener: Locator) => opener.evaluate(async (row: HTMLElement) => {
  row.click()
  const seen = new Set<string>()
  for (const end = performance.now() + 500; performance.now() < end;) {
    await new Promise(requestAnimationFrame)
    const artifact = document.querySelector('.detail:not([hidden]) .artifact-layer')
    if (artifact) seen.add(getComputedStyle(artifact).opacity)
  }
  return [...seen]
})

test('a bot keeps its artifact open through another bot, and closed once closed', async ({}, info) => {
  const [a, b] = twoNames('Kept artifact')
  await withBots([a, b], async (page, [id]) => {
    await show(page, a)
    await openArtifact(page, id!)
    await show(page, b)
    await expect(layer(page)).toHaveCount(0)

    // Back on A it is there at once, without fading in again.
    expect(await opacitiesAfterClick(rosterRow(page, a))).toEqual(['1'])
    await expect(heading(page)).toHaveText('Weekly report')
    await shoot(page.locator('body'), info.outputPath('a-still-open.png'))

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
  const [a, b] = twoNames('Artifact panel')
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
    await shoot(page.locator('body'), info.outputPath('artifact-and-panel.png'))
  })
})

test("an artifact opened from the Library in another's place has a message box of its own", async ({}, info) => {
  const name = `Artifact in place ${Date.now()}`
  await withBots([name], async (page, [id]) => {
    await show(page, name)
    for (const text of ['make-artifact', 'bottom-artifact']) await api(page, 'send', { botId: id, text })
    const library = await openDetails(page, 'Library')
    const row = (title: string) => library.locator('.library-row-open', { hasText: title })
    const button = (title: string) => layer(page).getByRole('button', { name: `Message about “${title}”`, exact: true })
    const field = layer(page).locator('.composer-input')
    await row('Weekly report').click()
    await button('Weekly report').click()
    await field.fill('Shorter, please')

    // The other one shows its button, there at once, and takes the keyboard.
    expect(await opacitiesAfterClick(row('Bottom report'))).toEqual(['1'])
    await expect(layer(page).locator('iframe').contentFrame().locator('main')).toHaveText('Bottom report')
    await expect(field).toHaveCount(0)
    await expect(layer(page)).toBeFocused()
    await shoot(page.locator('body'), info.outputPath('another-in-its-place.png'))
    await button('Bottom report').click()
    await expect(field).toBeFocused()
    await expect(field).toHaveAttribute('data-value', '')

    // The first one's message is still in its own box.
    await row('Weekly report').click()
    await expect(heading(page)).toHaveText('Weekly report')
    await expect(field).toHaveAttribute('data-value', 'Shorter, please')
    await expect(layer(page)).toBeFocused()
  })
})

test('an artifact opened while a narrow window puts the panel away leaves the panel for when there is room', async () => {
  const [a, b] = twoNames('Artifact narrow')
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
  const [a, b] = twoNames('Artifact unread')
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
    await taskRow(sidePanel(page), one).click()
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
