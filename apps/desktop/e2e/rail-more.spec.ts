import { test, expect, type CDPSession, type Page } from '@playwright/test'
import { chatWindowMinHeight } from '../src/shared/chat-layout.ts'
import { showOlderHost, showOnRail } from './app-model.ts'
import { attach, setViewport, useEnglish } from './sandbox.ts'

// The window's rail in a window too short for all of it (docs/design/ui-conventions.md): Workflows, Browser, Network and
// Extensions stand together under More, so the account's avatar at its foot is never cut off.

useEnglish()

const WHOLE = ['Bots', 'Threads', 'Workflows', 'Browser', 'Computers', 'Network', 'Extensions', 'Usage', 'Settings', 'Account']
const SHORT = ['Bots', 'Threads', 'More', 'Computers', 'Usage', 'Settings', 'Account']
const UNDER_MORE = ['Workflows', 'Browser', 'Network', 'Extensions']

const entry = (page: Page, name: string) => page.locator('.nav-rail').getByRole('button', { name, exact: true })
const menu = (page: Page) => page.locator('[role="menu"]:not([data-ending-style])')
const row = (page: Page, name: string) => menu(page).getByRole('menuitemradio', { name, exact: true })
const names = (page: Page) => page.locator('.nav-rail-entry').evaluateAll((all) => all.map((el) => el.getAttribute('aria-label')))

/** Attaches to a window `height` points high, and runs `check` in it. */
async function inWindow(height: number, check: (page: Page, cdp: CDPSession) => Promise<void>) {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  try {
    await setViewport(cdp, 1100, height)
    await check(page, cdp)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    // Takes back what a test showed on the rail, and an open menu.
    await page.reload().catch(() => {})
    await browser.close()
  }
}

test('the lowest window keeps four pages under More, and a higher one shows every page again', async () => {
  await inWindow(chatWindowMinHeight, async (page, cdp) => {
    await expect.poll(() => names(page)).toEqual(SHORT)
    const more = entry(page, 'More')
    await expect(more).not.toHaveAttribute('aria-current')
    for (const name of UNDER_MORE) {
      await more.click()
      await expect(menu(page).getByRole('menuitemradio')).toHaveText(UNDER_MORE)
      await row(page, name).click()
      await expect(menu(page)).toHaveCount(0)
      await expect(more, `${name} is under More`).toHaveAttribute('aria-current', 'true')
      await expect(more).toHaveClass(/selected/)
      await expect(page.locator('.nav-rail [aria-current]')).toHaveCount(1)
      await more.click()
      await expect(menu(page).locator('[aria-checked="true"]'), 'the page shown is the one checked').toHaveText([name])
      // Picking the page shown only closes the menu.
      await row(page, name).click()
      await expect(menu(page)).toHaveCount(0)
      await expect(more).toHaveAttribute('aria-current', 'true')
    }

    await setViewport(cdp, 1100, 760)
    await expect.poll(() => names(page)).toEqual(WHOLE)
    await expect(entry(page, UNDER_MORE.at(-1)!)).toHaveAttribute('aria-current', 'page')
  })
})

/** What can stand at the rail's foot above Settings, and the buttons it adds there. */
const FOOTS: { what: string; shown: { update?: boolean; notice?: boolean }; marks: string[] }[] = [
  { what: 'nothing more', shown: {}, marks: [] },
  { what: 'an update', shown: { update: true }, marks: ['.update-badge'] },
  { what: 'an update and the account notice', shown: { update: true, notice: true }, marks: ['.nav-rail-notice', '.update-badge'] },
]

/** Shows `foot` on the rail, once it stands there. */
async function showFoot(page: Page, foot: (typeof FOOTS)[number]) {
  await showOnRail(page, foot.shown)
  for (const mark of ['.nav-rail-notice', '.update-badge']) await expect(page.locator(`.nav-rail ${mark}`)).toHaveCount(foot.marks.includes(mark) ? 1 : 0)
}

/** The rail's buttons from the top, once each was found clear of the one above it and the avatar, the last, in the window. */
async function fitting(page: Page, what: string) {
  const { height, boxes } = await page.locator('.nav-rail').evaluate((rail) => ({
    height: innerHeight,
    boxes: [...rail.querySelectorAll('button')].map((el) => ({ name: el.getAttribute('aria-label') ?? '', ...el.getBoundingClientRect().toJSON() as DOMRect })),
  }))
  for (const [i, box] of boxes.slice(1).entries()) expect(box.top, `${what}, ${height} high: ${box.name} is clear of ${boxes[i]!.name}`).toBeGreaterThanOrEqual(boxes[i]!.bottom)
  expect(boxes.at(-1)!.name).toBe('Account')
  expect(boxes.at(-1)!.bottom, `${what}, ${height} high: the avatar is in the window`).toBeLessThanOrEqual(height)
  return boxes.map((box) => box.name)
}

// Before More, an update pushed 32 of the avatar's 40 points out of the lowest window, and the notice with it all of them.
test('an update or the account notice never pushes the avatar out of the lowest window', async () => {
  await inWindow(chatWindowMinHeight, async (page) => {
    for (const foot of FOOTS) {
      await showFoot(page, foot)
      await fitting(page, foot.what)
    }
  })
})

test('the rail goes from More to every page at one height, the same one up and down, later the more its foot holds', async () => {
  await inWindow(chatWindowMinHeight, async (page, cdp) => {
    const heights = Array.from({ length: 13 }, (_, i) => chatWindowMinHeight + 8 * i)
    let least = 0
    for (const foot of FOOTS) {
      await showFoot(page, foot)
      const withMore = async (height: number) => {
        await setViewport(cdp, 1100, height)
        return (await fitting(page, foot.what)).includes('More')
      }
      const up: boolean[] = []
      for (const height of heights) up.push(await withMore(height))
      const whole = up.indexOf(false)
      expect(up, `${foot.what}: More first, then every page`).toEqual(heights.map((_, i) => i < whole))
      expect(heights[whole], `${foot.what}: from a higher window on`).toBeGreaterThan(Math.max(least, chatWindowMinHeight))
      least = heights[whole]!
      const down: boolean[] = []
      for (const height of heights.toReversed()) down.push(await withMore(height))
      expect(down.toReversed(), `${foot.what}: at the same height on the way down`).toEqual(up)
    }
  })
})

test('the lowest window has room for a rail without Workflows, until its foot takes it', async () => {
  await inWindow(chatWindowMinHeight, async (page) => {
    const without = (all: string[]) => all.filter((name) => name !== 'Workflows')
    await expect.poll(() => names(page)).toEqual(SHORT)
    await showOlderHost(page, ['workflows'])
    await expect.poll(() => names(page)).toEqual(without(WHOLE))
    await showOnRail(page, { update: true, notice: true })
    await expect.poll(() => names(page)).toEqual(SHORT)
    await entry(page, 'More').click()
    await expect(menu(page).getByRole('menuitemradio')).toHaveText(without(UNDER_MORE))
  })
})

test('More works from the keyboard, and its menu goes with it when the window gets higher', async () => {
  await inWindow(chatWindowMinHeight, async (page, cdp) => {
    const more = entry(page, 'More')
    await expect(more).toHaveAttribute('aria-haspopup', 'menu')
    await expect(more).toHaveAttribute('aria-expanded', 'false')
    await more.focus()
    await page.keyboard.press('Enter')
    await expect(more).toHaveAttribute('aria-expanded', 'true')
    await expect.poll(() => menu(page).evaluate((el) => el.closest('.anchored-panel')!.contains(document.activeElement)), 'the menu took the focus').toBe(true)
    await page.keyboard.press('ArrowDown')
    await expect(row(page, 'Workflows')).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(row(page, 'Browser')).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(page.locator('[role="menu"]')).toHaveCount(0)
    await expect(more, 'Escape gives the focus back').toBeFocused()
    await expect(entry(page, 'Bots')).toHaveAttribute('aria-current', 'page')

    await page.keyboard.press('Enter')
    await expect.poll(() => menu(page).evaluate((el) => el.closest('.anchored-panel')!.contains(document.activeElement))).toBe(true)
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await expect(row(page, 'Browser')).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.locator('[role="menu"]')).toHaveCount(0)
    await expect(more).toHaveAttribute('aria-current', 'true')

    await more.click()
    await expect(menu(page)).toBeVisible()
    await setViewport(cdp, 1100, 760)
    await expect(page.locator('[role="menu"]'), 'no menu without More').toHaveCount(0)
    await expect.poll(() => names(page)).toEqual(WHOLE)
    await entry(page, 'Network').click()
    await expect(entry(page, 'Network'), 'the window takes clicks again').toHaveAttribute('aria-current', 'page')
  })
})

test('an install that failed marks More, and its page in the menu', async () => {
  await inWindow(chatWindowMinHeight, async (page, cdp) => {
    const more = entry(page, 'More')
    await expect(more.locator('[data-dot]')).toHaveCount(0)
    await showOnRail(page, { failedInstall: true })
    await expect(more.locator('[data-dot]')).toHaveAttribute('data-dot', 'failed')
    await more.click()
    await expect(menu(page).locator('[data-dot]')).toHaveCount(1)
    await expect(menu(page).getByRole('menuitemradio', { name: /^Extensions/ }).locator('[data-dot]')).toHaveAttribute('data-dot', 'failed')
    await page.keyboard.press('Escape')
    await setViewport(cdp, 1100, 760)
    await expect(entry(page, 'Extensions').locator('[data-dot]')).toHaveAttribute('data-dot', 'failed')
  })
})
