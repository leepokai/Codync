import { test, expect, type Page } from '@playwright/test'
import { attach, dragEdge, setViewport, withPrefs } from './sandbox.ts'

const KEY = 'desktopSidebarWidth'
const shown = (page: Page) => page.locator('.sidebar').evaluate((el) => Math.round(el.getBoundingClientRect().width))
const kept = (page: Page) => page.evaluate((key) => Number(localStorage.getItem(key)), KEY)

// The width the user dragged is theirs: a window too narrow for it only shows the list narrower for as long as it is.
test('the list narrows with the window and gets its own width back with the room', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const edge = page.getByRole('separator', { name: 'Resize sidebar' })
  const restore = await withPrefs(page, { [KEY]: 320, listHidden: false })
  try {
    await setViewport(cdp, 1200, 760)
    await expect.poll(() => shown(page)).toBe(320)

    await setViewport(cdp, 720, 520)
    await expect.poll(() => shown(page)).toBeLessThan(240)
    const narrow = await shown(page)
    await setViewport(cdp, 1200, 760)
    await expect.poll(() => shown(page)).toBe(320)

    // Pushed against the limit of a narrow window the list can't grow, so there is no new width to keep.
    await setViewport(cdp, 720, 520)
    await expect.poll(() => shown(page)).toBe(narrow)
    await dragEdge(edge, 60)
    expect(await kept(page)).toBe(320)

    // Opened again while narrow, then given room.
    await page.reload()
    await expect.poll(() => shown(page)).toBe(narrow)
    await setViewport(cdp, 1200, 760)
    await expect.poll(() => shown(page)).toBe(320)

    // A width the user drags replaces it, and outlives a narrow window too.
    await dragEdge(edge, 40)
    await expect.poll(() => shown(page)).toBe(360)
    expect(await kept(page)).toBe(360)
    await setViewport(cdp, 720, 520)
    await expect.poll(() => shown(page)).toBe(narrow)
    await setViewport(cdp, 1200, 760)
    await expect.poll(() => shown(page)).toBe(360)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    await browser.close()
  }
})
