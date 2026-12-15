import { test, expect, type Locator, type Page } from '@playwright/test'
import { join } from 'node:path'
import { api, attach, echoBot, frames, openDetails, rosterRow, setViewport, shoot, typeMessage } from './sandbox.ts'

// What scrolls under a header, the details panel's tabs or the composer fades out into the fill behind it (one shared
// treatment, `.scroll-edge` / `.scroll-edges` in controls.css, docs/guides/desktop-styles.md): the sidebar's edge is
// one box from the window's top to below the header (no step where the header ends), off at rest and in once the list
// scrolls. `SCROLL_EDGE_SHOTS=<dir>` also saves the sidebar, the details panel and the chat, light and dark.

async function shootThemes(page: Page, target: Locator, name: string) {
  const dir = process.env.SCROLL_EDGE_SHOTS
  if (!dir) return
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme })
    await frames(page, 2)
    await shoot(target, join(dir, `${name}-${scheme}.png`))
  }
  await page.emulateMedia({ colorScheme: null })
}

/** Scrolls `scroller` to `top` and waits for the scroll-driven edges to follow. */
async function scrollTo(page: Page, scroller: Locator, top: number) {
  await scroller.evaluate((el, top) => { el.scrollTop = top }, top)
  await frames(page, 2)
}

type Pseudo = '::before' | '::after'

/** The opacity of `edge` (or of its `pseudo` element). */
const opacity = (edge: Locator, pseudo?: Pseudo) =>
  edge.evaluate((el, pseudo) => Number(getComputedStyle(el, pseudo).opacity), pseudo)

/** An edge element draws: a box with height, masked along the scrim (a mask that fails to resolve computes `none`). */
async function expectDrawn(edge: Locator, name: string) {
  expect((await edge.boundingBox())?.height ?? 0, `${name}: has a box`).toBeGreaterThan(0)
  expect(await edge.evaluate((el) => getComputedStyle(el).maskImage), `${name}: masked`).not.toBe('none')
}

test('Rows fade out under the sidebar header, the panel tabs and the composer', async () => {
  const { browser, page } = await attach()
  // Wide enough for the chat's title pill, which opens the details panel beside it.
  const cdp = await page.context().newCDPSession(page)
  await setViewport(cdp, 1100, 760)
  const stamp = Date.now()
  const bots: string[] = []
  try {
    for (let i = 0; i < 24; i++) bots.push((await echoBot(page, `Edge ${String(i).padStart(2, '0')} ${stamp}`)).id)
    await expect(rosterRow(page, `Edge 23 ${stamp}`)).toHaveCount(1)

    const roster = page.locator('.sidebar .roster')
    await scrollTo(page, roster, 30)
    await shootThemes(page, page.locator('.sidebar'), 'sidebar')
    const edge = page.locator('.sidebar .scroll-edge.top')
    expect(await opacity(edge), 'in once scrolled').toBe(1)
    const [header, fade] = [await page.locator('.sidebar-header').boundingBox(), await edge.boundingBox()]
    expect(fade!.y, 'from the top').toBeLessThanOrEqual(header!.y)
    expect(fade!.y + fade!.height, 'to below the header').toBeGreaterThan(header!.y + header!.height)
    // Clicks go through it to the row beneath (the first row under the fade stays clickable).
    expect(await edge.evaluate((el) => getComputedStyle(el).pointerEvents)).toBe('none')
    const under = { x: fade!.x + fade!.width / 2, y: fade!.y + fade!.height - 4 }
    expect(await roster.evaluate((el, { x, y }) => el.contains(document.elementFromPoint(x, y)), under), 'the row under it takes the click').toBe(true)
    await scrollTo(page, roster, 0)
    expect(await opacity(edge), 'off at rest').toBe(0)

    // The chat: messages fade under the window's top and under the composer.
    await rosterRow(page, `Edge 00 ${stamp}`).click()
    for (let i = 0; i < 6; i++) {
      await typeMessage(page, `Message ${i}\n${'A line that takes some room. '.repeat(6)}`)
      // Answered: the box asks again instead of queueing.
      await expect(page.locator('.composer:not(.thread-chat .composer) .composer-input')).toHaveAttribute('data-placeholder', /^Ask /)
    }
    await shootThemes(page, page.locator('.chat-view').first(), 'chat')
    await expectDrawn(page.locator('.chat-view .scroll-edge.top').first(), 'chat top')
    await expectDrawn(page.locator('.composer-dock .scroll-edge.bottom').first(), 'composer')

    // The details panel: its view fades out under the tabs.
    const panel = await openDetails(page, 'Settings')
    const view = panel.locator('.panel-pane .details-scroll').first()
    await scrollTo(page, view, 0)
    expect(await opacity(view, '::before'), "the panel's top edge, off at rest").toBe(0)
    expect(await opacity(view, '::after'), "the panel's bottom edge, in while there is more").toBe(1)
    await scrollTo(page, view, 80)
    await shootThemes(page, panel, 'panel')
    expect(await opacity(view, '::before'), "the panel's top edge, in once scrolled").toBe(1)
    const height = await view.evaluate((el) => getComputedStyle(el, '::before').height)
    expect(parseFloat(height), 'longer than a hard line').toBeGreaterThanOrEqual(32)
    await scrollTo(page, view, 1e6)
    expect(await opacity(view, '::after'), "the panel's bottom edge, off at the end").toBe(0)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
