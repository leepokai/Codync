import { test, expect, type Locator } from '@playwright/test'
import { animationsDone, api, artifactBot, attach, contrast, frames, setViewport, shoot } from './sandbox.ts'

// Publish through the real host/MCP path, so the viewer has the same card and reply target as a real artifact.
test('artifact keyboard navigation preserves renaming, menus and the message box', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const oldViewer = page.locator('.artifact-layer')
  if (await oldViewer.count()) await oldViewer.getByRole('button', { name: 'Close artifact', exact: true }).click()
  const name = `Artifact keyboard ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await artifactBot(page, name)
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
    // The message box starts as a button, which Tab reaches after the page; Return opens it, ready to type.
    const composer = layer.locator('.composer .composer-input')
    const unfold = layer.getByRole('button', { name: 'Message about “Renamed report”', exact: true })
    await expect(composer).toHaveCount(0)
    for (let i = 0; i < 8 && !(await unfold.evaluate((button) => button === document.activeElement)); i++) await page.keyboard.press('Tab')
    await expect(unfold).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(composer).toBeFocused()
    await composer.fill('Draft stays here')
    // Escape folds the box first and only then leaves the artifact, which opens again on what was left unsent.
    await page.keyboard.press('Escape')
    await expect(composer).toHaveCount(0)
    await expect(unfold).toBeFocused()
    await expect(layer).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(layer).toBeHidden()
    await card.click()
    await expect(composer).toHaveAttribute('data-value', 'Draft stays here')
    await expect(layer).toBeFocused()
    await layer.getByRole('button', { name: 'Collapse', exact: true }).click()
    await expect(composer).toHaveCount(0)
    await unfold.click()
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
    const bot = await artifactBot(page, name)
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

// An artifact brings its own colors: a white page in the dark app, a black one in the light. At its top nothing has scrolled
// under the header yet, and there it lies on the page itself.
test("an artifact's title and buttons read over a light and a dark page, at its top and scrolled", () =>
  inViewer('Artifact title', 'tall-artifact', async (layer) => {
    const page = layer.page()
    const cdp = await page.context().newCDPSession(page)
    const html = layer.locator('iframe').contentFrame().locator('html')
    const title = layer.getByTitle('Rename artifact').getByText('Tall report')
    const buttons = ['Close artifact', 'Share artifact'].map((name) => layer.getByRole('button', { name, exact: true }).locator('[data-symbol]'))
    await expect(title).toBeVisible()
    for (const theme of ['light', 'dark']) {
      await cdp.send('Emulation.setEmulatedMedia', {
        features: [{ name: 'prefers-color-scheme', value: theme }, { name: 'prefers-reduced-transparency', value: 'no-preference' }],
      })
      for (const ground of ['white', 'black']) {
        for (const scrolled of [0, 300]) {
          await html.evaluate((_, { ground, scrolled }) => {
            document.body.style.background = ground
            document.body.querySelectorAll('p').forEach((row) => { row.style.background = 'none' })
            window.scrollTo(0, scrolled)
          }, { ground, scrolled })
          await expect.poll(() => html.evaluate(() => window.scrollY)).toBe(scrolled)
          await frames(page, 2)
          await animationsDone(layer)
          const at = `${theme} app, ${ground} page at ${scrolled}`
          expect(await contrast(title), `the title, ${at}`).toBeGreaterThanOrEqual(4.5)
          for (const button of buttons) expect(await contrast(button), `a button, ${at}`).toBeGreaterThanOrEqual(3)
          await shoot(layer, test.info().outputPath(`title-${theme}-${ground}-${scrolled}.png`))
        }
      }
    }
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
test("an artifact's absolutely placed page fits between the viewer header and the message button", () =>
  inViewer('Artifact absolute', 'absolute-artifact', async (layer) => {
    const frame = layer.locator('iframe').contentFrame()
    const top = (id: string) => frame.locator(id).evaluate((el) => el.getBoundingClientRect().top)
    await expect.poll(() => top('#page')).toBe(60)
    const { height } = (await layer.locator('.composer-dock').boundingBox())!
    expect(await frame.locator('#page').evaluate((page) => innerHeight - page.getBoundingClientRect().bottom), 'it ends above the message button').toBeCloseTo(height, 0)
    expect(await top('#first'), 'what it holds moves with it, once').toBe(60)
    expect(await top('#skip'), 'a link hidden above the top stays hidden').toBe(-40)
  }))

// The page runs on behind the message box and the button it folds into, and keeps what it has at its end clear of them:
// each button there can be clicked, folded or open, however tall the box gets.
test("an artifact's bottom buttons stay clear of the message box", () =>
  inViewer('Artifact bottom', 'bottom-artifact', async (layer) => {
    const page = layer.page()
    const cdp = await page.context().newCDPSession(page)
    const frame = layer.locator('iframe').contentFrame()
    const composer = layer.locator('.composer .composer-input')
    const dock = layer.locator('.composer-dock')
    const unfold = layer.getByRole('button', { name: 'Message about “Bottom report”', exact: true })
    let clicks = 0
    const clickAll = async () => {
      clicks += 1
      for (const [id, name, end] of [['#foot', 'Foot button', false], ['#last', 'Last button', true], ['#pinned', 'Pinned button', true]] as const) {
        const button = frame.locator(id)
        await button.evaluate((_, y) => window.scrollTo(0, y), end ? 1e6 : 0)
        // Without another scroll: the window's end, the page's end and what is pinned to the window all meet the box's edge.
        await expect.poll(async () => {
          const [at, box] = await Promise.all([button.boundingBox(), dock.boundingBox()])
          return Math.round(box!.y - at!.y - at!.height)
        }, `${name} ends where the message box starts`).toBe(0)
        // A real click: it fails when anything of the app's lies over the button.
        await button.click()
        await expect(button).toHaveText(`${name} ${clicks}`)
      }
      const [view, whole] = await Promise.all([layer.locator('iframe').boundingBox(), layer.boundingBox()])
      expect(view!.y + view!.height, 'the page runs on to the end of the window').toBe(whole!.y + whole!.height)
      return (await dock.boundingBox())!.height
    }
    try {
      await setViewport(cdp, 1180, 760)
      await expect(unfold).toBeVisible()
      const folded = await clickAll()
      await shoot(layer, test.info().outputPath('artifact-bottom-folded.png'))
      // Beside the button the page shows, so what it has there takes the clicks.
      const strip = (await dock.boundingBox())!
      await frame.locator('html').evaluate(() => window.scrollTo(0, 0))
      await page.mouse.click(strip.x + 40, strip.y + strip.height / 2)
      await expect(frame.locator('#more')).toHaveText('More 1')

      await unfold.click()
      await expect(composer).toBeFocused()
      const oneLine = await clickAll()
      expect(oneLine).toBeGreaterThan(folded)
      await shoot(layer, test.info().outputPath('artifact-bottom.png'))
      await composer.fill(Array.from({ length: 8 }, (_, line) => `Line ${line}`).join('\n'))
      await expect.poll(async () => (await dock.boundingBox())!.height).toBeGreaterThan(oneLine + 40)
      await clickAll()
      await shoot(layer, test.info().outputPath('artifact-bottom-tall-box.png'))
      await setViewport(cdp, 720, 520)
      await clickAll()
      await shoot(layer, test.info().outputPath('artifact-bottom-small-window.png'))
      await layer.getByRole('button', { name: 'Collapse', exact: true }).click()
      await expect(composer).toHaveCount(0)
      await clickAll()
    } finally {
      await cdp.send('Emulation.clearDeviceMetricsOverride')
    }
  }))
