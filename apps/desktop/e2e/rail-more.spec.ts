import { test, expect, type Page } from '@playwright/test'
import { chatWindowMinHeight } from '../src/shared/chat-layout.ts'
import { showOlderHost, showOnRail } from './app-model.ts'
import { attach, setViewport, useEnglish, withPrefs } from './sandbox.ts'

// The rail of a low window (docs/design/ui-conventions/desktop-rail.md): without a place to spare above its foot, Workflows,
// Browser, Network and Extensions stand together under More, and the account's avatar is never cut off.

useEnglish()

const WHOLE = ['Bots', 'Threads', 'Workflows', 'Browser', 'Computers', 'Network', 'Extensions', 'Usage', 'Settings', 'Account']
const SHORT = ['Bots', 'Threads', 'More', 'Computers', 'Usage', 'Settings', 'Account']
const UNDER_MORE = ['Workflows', 'Browser', 'Network', 'Extensions']

const entry = (page: Page, name: string) => page.locator('.nav-rail').getByRole('button', { name, exact: true })
const menu = (page: Page) => page.locator('[role="menu"]:not([data-ending-style])')
const row = (page: Page, name: string) => menu(page).getByRole('menuitemradio', { name, exact: true })
const names = (page: Page) => page.locator('.nav-rail-entry').evaluateAll((all) => all.map((el) => el.getAttribute('aria-label')))
const menuTakesFocus = (page: Page) =>
  expect.poll(() => menu(page).evaluate((el) => el.closest('.anchored-panel')!.contains(document.activeElement)), 'the menu took the focus').toBe(true)

/** Attaches to a window `height` points high, and runs `check` in it; `resize` gives it another height. */
async function inWindow(height: number, check: (page: Page, resize: (height: number) => Promise<void>) => Promise<void>) {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const resize = (height: number) => setViewport(cdp, 1100, height)
  try {
    await resize(height)
    await check(page, resize)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    // Takes back what a test showed on the rail, and an open menu.
    await page.reload().catch(() => {})
    await browser.close()
  }
}

test('the lowest window keeps four pages under More, and a higher one shows every page again', async () => {
  await inWindow(chatWindowMinHeight, async (page, resize) => {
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

    await resize(760)
    await expect.poll(() => names(page)).toEqual(WHOLE)
    await expect(entry(page, UNDER_MORE.at(-1)!)).toHaveAttribute('aria-current', 'page')
  })
})

// In a higher window a page's own entry, pressed again, hides its list; here Toggle Sidebar does (the manual's Browser page).
test('in a low window Toggle Sidebar hides the list beside a page, and the page picked again in More leaves it', async () => {
  await inWindow(chatWindowMinHeight, async (page) => {
    const restore = await withPrefs(page, { listHidden: false })
    const list = page.locator('.sidebar')
    const toggle = page.getByRole('button', { name: 'Toggle Sidebar', exact: true })
    try {
      for (const name of ['Workflows', 'Browser']) {
        for (const time of ['picked', 'picked again']) {
          await entry(page, 'More').click()
          await row(page, name).click()
          await expect(menu(page)).toHaveCount(0)
          await expect(list, `${name} ${time}: its list shows`).not.toHaveAttribute('inert')
        }
        await toggle.click()
        await expect(list, `${name}: Toggle Sidebar hides its list`).toHaveAttribute('inert')
        await toggle.click()
        await expect(list, `${name}: Toggle Sidebar brings it back`).not.toHaveAttribute('inert')
      }
    } finally {
      await restore()
    }
  })
})

/** What can stand at the rail's foot above Settings, and the lowest window that then shows every page. */
const FOOTS: { what: string; shown: { update?: boolean; notice?: boolean }; whole: number }[] = [
  { what: 'nothing more', shown: {}, whole: 552 },
  { what: 'an update', shown: { update: true }, whole: 588 },
  { what: 'the account notice', shown: { notice: true }, whole: 592 },
  { what: 'an update and the account notice', shown: { update: true, notice: true }, whole: 628 },
]

/** Shows `foot` on the rail, once it stands there. */
async function showFoot(page: Page, foot: (typeof FOOTS)[number]) {
  await showOnRail(page, foot.shown)
  await expect(page.locator('.nav-rail .nav-rail-notice')).toHaveCount(foot.shown.notice ? 1 : 0)
  await expect(page.locator('.nav-rail .update-badge')).toHaveCount(foot.shown.update ? 1 : 0)
}

/** Checks that each of the rail's buttons is clear of the one above it, and the avatar, the last, in the window. */
async function checkFit(page: Page, what: string) {
  const { height, boxes } = await page.locator('.nav-rail').evaluate((rail) => ({
    height: innerHeight,
    boxes: [...rail.querySelectorAll('button')].map((el) => ({ name: el.getAttribute('aria-label') ?? '', ...el.getBoundingClientRect().toJSON() as DOMRect })),
  }))
  for (const [i, box] of boxes.slice(1).entries()) expect(box.top, `${what}, ${height} high: ${box.name} is clear of ${boxes[i]!.name}`).toBeGreaterThanOrEqual(boxes[i]!.bottom)
  expect(boxes.at(-1)!.name).toBe('Account')
  expect(boxes.at(-1)!.bottom, `${what}, ${height} high: the avatar is in the window`).toBeLessThanOrEqual(height)
}

// Before More, an update pushed 32 of the avatar's 40 points out of the lowest window, and the notice with it all of them.
test('an update or the account notice never pushes the avatar out of the lowest window', async () => {
  await inWindow(chatWindowMinHeight, async (page) => {
    for (const foot of FOOTS) {
      await showFoot(page, foot)
      await checkFit(page, foot.what)
    }
  })
})

/** Counts how often the rail goes from More to every page or back, also where it is over by the next frame. What it returns
 * says how often since it was last asked. */
async function countSwitches(page: Page) {
  await page.evaluate(() => {
    const pages = document.querySelector('.nav-rail-pages')!
    const counted = window as unknown as { railSwitches: number }
    const folded = () => pages.querySelector('[data-page="network"]') === null
    let before = folded()
    counted.railSwitches = 0
    new MutationObserver(() => {
      if (folded() === before) return
      before = !before
      counted.railSwitches++
    }).observe(pages, { childList: true })
  })
  return () => page.evaluate(() => {
    const counted = window as unknown as { railSwitches: number }
    const switches = counted.railSwitches
    counted.railSwitches = 0
    return switches
  })
}

test('every page shows while a place stays empty above the foot, and a slow drag over that height switches once each way', async () => {
  await inWindow(chatWindowMinHeight, async (page, resize) => {
    const switches = await countSwitches(page)
    for (const foot of FOOTS) {
      await showFoot(page, foot)
      const up = [...Array.from({ length: 9 }, (_, i) => foot.whole - 5 + i), 760]
      for (const height of [...up, ...up.toReversed()]) {
        await resize(height)
        await expect.poll(() => names(page), `${foot.what}, ${height} high`).toEqual(height < foot.whole ? SHORT : WHOLE)
        await checkFit(page, foot.what)
      }
      expect(await switches(), `${foot.what}: up and back down`).toBe(2)
    }
  })
})

test('a rail without Workflows shows every page in a lower window, until its foot needs the room', async () => {
  // Seven pages do from 508 on, and with an update and the notice from 584.
  await inWindow(520, async (page) => {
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
  await inWindow(chatWindowMinHeight, async (page, resize) => {
    const more = entry(page, 'More')
    await expect(more).toHaveAttribute('aria-haspopup', 'menu')
    await expect(more).toHaveAttribute('aria-expanded', 'false')
    await more.focus()
    await page.keyboard.press('Enter')
    await expect(more).toHaveAttribute('aria-expanded', 'true')
    await menuTakesFocus(page)
    await page.keyboard.press('ArrowDown')
    await expect(row(page, 'Workflows')).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(row(page, 'Browser')).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(page.locator('[role="menu"]')).toHaveCount(0)
    await expect(more, 'Escape gives the focus back').toBeFocused()
    await expect(entry(page, 'Bots')).toHaveAttribute('aria-current', 'page')

    await page.keyboard.press('Enter')
    await menuTakesFocus(page)
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await expect(row(page, 'Browser')).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.locator('[role="menu"]')).toHaveCount(0)
    await expect(more).toHaveAttribute('aria-current', 'true')

    await more.click()
    await expect(menu(page)).toBeVisible()
    await resize(760)
    await expect(page.locator('[role="menu"]'), 'no menu without More').toHaveCount(0)
    await expect.poll(() => names(page)).toEqual(WHOLE)
    await entry(page, 'Network').click()
    await expect(entry(page, 'Network'), 'the window takes clicks again').toHaveAttribute('aria-current', 'page')
  })
})

test('an install that failed marks More, and its page in the menu', async () => {
  await inWindow(chatWindowMinHeight, async (page, resize) => {
    const more = entry(page, 'More')
    await expect(more.locator('[data-dot]')).toHaveCount(0)
    await showOnRail(page, { failedInstall: true })
    await expect(more.locator('[data-dot]')).toHaveAttribute('data-dot', 'failed')
    await more.click()
    await expect(menu(page).locator('[data-dot]')).toHaveCount(1)
    await expect(menu(page).getByRole('menuitemradio', { name: /^Extensions/ }).locator('[data-dot]')).toHaveAttribute('data-dot', 'failed')
    await page.keyboard.press('Escape')
    await resize(760)
    await expect(entry(page, 'Extensions').locator('[data-dot]')).toHaveAttribute('data-dot', 'failed')
  })
})

test("More's icon is four circles, the system's symbol or, where it has none, our own", async () => {
  await inWindow(chatWindowMinHeight, async (page) => {
    const icon = entry(page, 'More').locator('[data-symbol="circle.grid.2x2"]')
    if (process.platform === 'darwin') {
      await expect(icon).toHaveCSS('mask-image', /circle\.grid\.2x2\./)
      // Linux and Windows have no SF Symbols: a window that finds no list of them draws the app's own icons.
      await page.route('**/symbols/manifest.json', (route) => route.fulfill({ status: 404 }), { times: 1 })
      await page.reload()
    }
    await expect(icon.locator('circle')).toHaveCount(4)
  })
})
