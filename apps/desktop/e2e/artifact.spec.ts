import { test, expect, type Locator } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setViewport, shoot, withPrefs } from './sandbox.ts'

// Publish through the real host/MCP path, so the viewer has the same card and reply target as a real artifact.
test('artifact keyboard navigation preserves renaming, menus and the message box', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const oldViewer = page.locator('.artifact-layer')
  if (await oldViewer.count()) await oldViewer.getByRole('button', { name: 'Close artifact', exact: true }).click()
  const name = `Artifact keyboard ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'make-artifact' })
    await page.locator('.roster-row', { hasText: name }).click()
    const card = page.locator('.artifact-card').last()
    await expect(card).toBeVisible()
    const layer = page.locator('.artifact-layer')
    await card.click()
    await expect(layer).toBeFocused()
    await page.keyboard.press('Tab')
    await expect(layer.getByRole('button', { name: 'Close artifact', exact: true })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(layer).toBeHidden()
    await expect(card).toBeVisible()

    await card.click()
    await layer.getByTitle('Rename artifact').click()
    const title = layer.getByRole('textbox', { name: 'Artifact title', exact: true })
    await title.fill('Canceled title')
    await title.press('Escape')
    await expect(layer).toBeVisible()
    await expect(layer.getByTitle('Rename artifact')).toContainText('Weekly report')
    await expect(layer).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(layer).toBeHidden()

    await card.click()
    await layer.getByTitle('Rename artifact').click()
    await title.fill('Renamed report')
    await title.press('Enter')
    await expect(layer.getByTitle('Rename artifact')).toContainText('Renamed report')
    await expect(layer).toBeFocused()
    await layer.getByTitle('Rename artifact').click()
    const composer = layer.locator('.composer .composer-input')
    await composer.click()
    await expect(composer).toBeFocused()
    await composer.fill('Draft stays here')
    await composer.press('Escape')
    await expect(layer).toBeVisible()
    await expect(composer).toHaveAttribute('data-value', 'Draft stays here')

    await layer.getByRole('button', { name: 'Share artifact' }).click()
    await expect(page.getByRole('menuitem', { name: 'Save as HTML' })).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('menuitem', { name: 'Save as HTML' })).toBeHidden()
    await expect(layer).toBeVisible()
    await layer.locator('iframe').contentFrame().locator('h1').click()
    await layer.getByRole('button', { name: 'Close artifact', exact: true }).click()
    await expect(layer).toBeHidden()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// Publishes the fixture's artifact for `prompt` on a new bot, opens its viewer and runs `check` on it.
async function inViewer(label: string, prompt: string, check: (layer: Locator) => Promise<void>) {
  const { browser, page } = await attach()
  const name = `${label} ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: prompt })
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.artifact-card').last().click()
    await check(page.locator('.artifact-layer'))
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
}

// The viewer's header is the chat's blurred edge over the artifact: the page starts below it and scrolls under it.
test('an artifact starts below the viewer header and scrolls under its blur', () =>
  inViewer('Artifact header', 'tall-artifact', async (layer) => {
    // CI's macOS runners have Reduce transparency on, which leaves the blur out. Ends with the connection.
    const page = layer.page()
    const cdp = await page.context().newCDPSession(page)
    const transparency = (value: string) => cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-transparency', value }] })
    await transparency('reduce')
    await expect(layer.locator('.top-chrome .scroll-edge')).toHaveCSS('backdrop-filter', 'none')
    await transparency('no-preference')
    const frame = layer.locator('iframe')
    const header = await layer.locator('.top-chrome-row').boundingBox()
    const body = await frame.boundingBox()
    // The frame runs under the header, which blurs what passes beneath it.
    expect(body?.y).toBe((await layer.boundingBox())?.y)
    await expect(layer.locator('.top-chrome .scroll-edge')).toHaveCSS('backdrop-filter', 'blur(6px)')
    // Unscrolled, the artifact's first line sits below the header.
    const title = frame.contentFrame().getByRole('heading', { name: 'Tall report' })
    await expect(title).toBeVisible()
    const top = await title.boundingBox()
    expect(top!.y).toBeGreaterThanOrEqual(header!.y + header!.height)
    await shoot(layer, test.info().outputPath('artifact-top.png'))
    await frame.contentFrame().locator('html').evaluate(() => window.scrollTo(0, 300))
    await expect.poll(() => frame.contentFrame().locator('html').evaluate(() => window.scrollY)).toBe(300)
    await shoot(layer, test.info().outputPath('artifact-scrolled.png'))
  }))

// Chromium has no obscured inset (WebKit's on the iPhone), so the viewer moves a page's own top bar below its header.
test("an artifact's sticky top bar stays below the viewer header", () =>
  inViewer('Artifact sticky', 'sticky-artifact', async (layer) => {
    const frame = layer.locator('iframe').contentFrame()
    await expect(frame.getByText('Sticky bar')).toBeVisible()
    await frame.locator('html').evaluate(() => window.scrollTo(0, 600))
    await expect.poll(() => frame.locator('html').evaluate(() => window.scrollY)).toBe(600)
    // Stuck to the page's top, it sits just below the header; one stuck inside its own scrolling box stays put.
    await expect.poll(() => frame.locator('#bar').evaluate((bar) => bar.getBoundingClientRect().top)).toBe(60)
    await expect(frame.locator('#inner')).toHaveCSS('top', '0px')
    await shoot(layer, test.info().outputPath('artifact-sticky.png'))
  }))

// The viewer's additions leave the page's own layout alone: its standards mode, its bottom, its held and restyled bars.
test("an artifact's own layout survives the viewer header", () =>
  inViewer('Artifact layout', 'layout-artifact', async (layer) => {
    const frame = layer.locator('iframe').contentFrame()
    await expect(frame.getByText('Layout report')).toBeVisible()
    const html = frame.locator('html')
    expect(await html.evaluate(() => document.compatMode)).toBe('CSS1Compat')
    // Sized to the window, the page shrinks by the header so its bottom bar stays in the frame.
    expect(await frame.locator('#footer').evaluate((footer) => footer.getBoundingClientRect().bottom - innerHeight)).toBeLessThanOrEqual(0)
    // A fixed bar a transformed box holds moves with that box, once.
    expect(await frame.locator('#held-bar').evaluate((bar) => bar.getBoundingClientRect().top - bar.parentElement!.getBoundingClientRect().top)).toBe(0)
    // A bar moved below the header takes the page's own top again when a class changes it.
    await expect.poll(() => frame.locator('#pin').evaluate((pin) => pin.getBoundingClientRect().top)).toBe(60)
    await frame.locator('#pin').evaluate((pin) => pin.classList.add('low'))
    await expect(frame.locator('#pin')).toHaveCSS('top', '48px')
    await frame.locator('#pin').evaluate((pin) => pin.classList.remove('low'))
    await expect(frame.locator('#pin')).toHaveCSS('top', '60px')
  }))

// A full-page element placed from the window, with no positioned ancestor, doesn't follow the page's margin by itself.
test("an artifact's absolutely placed page starts below the viewer header", () =>
  inViewer('Artifact absolute', 'absolute-artifact', async (layer) => {
    const frame = layer.locator('iframe').contentFrame()
    const top = (id: string) => frame.locator(id).evaluate((el) => el.getBoundingClientRect().top)
    await expect.poll(() => top('#page')).toBe(60)
    expect(await frame.locator('#page').evaluate((page) => page.getBoundingClientRect().bottom - innerHeight)).toBe(0)
    expect(await top('#first'), 'what it holds moves with it, once').toBe(60)
    expect(await top('#skip'), 'a link hidden above the top stays hidden').toBe(-40)
  }))

// The message box sits below the page, not over it: what the page has at its bottom can be clicked, however tall the box gets.
test("an artifact's bottom buttons stay above the message box", () =>
  inViewer('Artifact bottom', 'bottom-artifact', async (layer) => {
    const page = layer.page()
    const cdp = await page.context().newCDPSession(page)
    const frame = layer.locator('iframe').contentFrame()
    const composer = layer.locator('.composer .composer-input')
    const dock = layer.locator('.composer-dock')
    // The small window narrows the list, and the app keeps that width.
    const restore = await withPrefs(page, { desktopSidebarWidth: 266 })
    const clickBoth = async () => {
      for (const id of ['#pinned', '#last']) {
        const button = frame.locator(id)
        await button.evaluate((el) => { el.textContent = 'Ready' })
        await frame.locator('html').evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight))
        // A real click: it fails when anything of the app's lies over the button.
        await button.click()
        await expect(button).toHaveText('Clicked')
      }
      const view = (await layer.locator('iframe').boundingBox())!
      const box = (await dock.boundingBox())!
      expect(view.y + view.height, 'the page ends where the message box starts').toBeCloseTo(box.y, 0)
      return box.height
    }
    try {
      await setViewport(cdp, 1180, 760)
      await expect(composer).toBeVisible()
      const oneLine = await clickBoth()
      await shoot(layer, test.info().outputPath('artifact-bottom.png'))
      await composer.fill(Array.from({ length: 8 }, (_, line) => `Line ${line}`).join('\n'))
      await expect.poll(async () => (await dock.boundingBox())!.height).toBeGreaterThan(oneLine + 40)
      await clickBoth()
      await shoot(layer, test.info().outputPath('artifact-bottom-tall-box.png'))
      await setViewport(cdp, 720, 520)
      await clickBoth()
      await shoot(layer, test.info().outputPath('artifact-bottom-small-window.png'))
    } finally {
      await cdp.send('Emulation.clearDeviceMetricsOverride')
      await restore()
    }
  }))
