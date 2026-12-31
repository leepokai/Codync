import { existsSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { expect, test as base, type Page } from '@playwright/test'
import { NOW } from '../../src/renderer/demo/screens-chats.ts'
import { pairingWindow } from '../../src/shared/chat-layout.ts'
import type { TextMenuTarget, WindowCommand } from '../../src/shared/ipc.ts'
import { PANEL } from '../../src/shared/island.ts'

const build = resolve(__dirname, '../../test-results/screenshots-build')
// The committed copies of the SF Symbols: making them (`npm run icons`) needs a Mac.
const symbols = resolve(__dirname, '../../../../web/public/demo/desktop/symbols')

/** The demo's page, with a fixed clock and fixed dice, that asks nothing of the network. */
export const test = base.extend({
  page: async ({ page, baseURL }, use) => {
    const origin = new URL(baseURL!)
    await page.route('**/*', (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== origin.origin) return route.abort()
      const path = decodeURIComponent(url.pathname.slice(origin.pathname.length)) || 'index.html'
      const file = path.startsWith('symbols/') ? join(symbols, path.slice('symbols/'.length)) : join(build, path)
      return existsSync(file) ? route.fulfill({ path: file }) : route.fulfill({ status: 404 })
    })
    const errors: string[] = []
    page.on('pageerror', (error) => errors.push(String(error)))
    // The demo says so in its console, and shows its notice (fake-host.ts): the answer belongs in demo/screens.ts.
    page.on('console', (line) => line.text().startsWith('web demo:') && errors.push(line.text()))
    await page.clock.setFixedTime(NOW)
    // A new bot's look is drawn by lot (views/bots/drafts.ts).
    await page.addInitScript(() => {
      let seed = 1
      Math.random = () => (seed = (seed * 16807) % 2147483647) / 2147483647
    })
    // Chromium draws an icon from the closest size of the same file it has decoded, so its pixels would depend on which
    // icons were on screen before. A file name per size keeps every icon to its own.
    await page.addInitScript(() => {
      const apart = (icon: HTMLElement) => {
        const size = `?${encodeURIComponent(icon.style.width)}`
        if (!icon.style.maskImage.includes(size)) icon.style.maskImage = icon.style.maskImage.replace(/\.png.*/, `.png${size}")`)
      }
      new MutationObserver(() => document.querySelectorAll<HTMLElement>('span[data-symbol]').forEach(apart))
        .observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['style'] })
    })
    await visit(page)
    await use(page)
    expect(errors, 'the page threw, or asked the demo what it has no answer for').toEqual([])
  },
})

/** The app's windows beside the chats', each of a size no one can change: what they show once they are up. */
const WINDOWS = {
  pairing: { ...pairingWindow, shows: '.pairing-qr' },
  island: { ...PANEL, shows: '.island[data-mode="approval"]' },
}

/** Whether the page is one of those windows, at its size already. */
export const isOtherWindow = (page: Page) => new URL(page.url()).searchParams.has('window')

/** Opens the window: in the chats, or where the demo's bridge starts it for `start` (demo/bridge.ts), or the app's `other`
 * window; the story in long words, where the project says so. */
export async function visit(page: Page, start?: 'welcome' | 'access' | 'no-host' | 'offline', other?: keyof typeof WINDOWS) {
  const { words } = test.info().project.metadata as { words?: 'long' }
  const query = new URLSearchParams({ ...(start && { start }), ...(other && { window: other }), ...(words && { words }) }).toString()
  if (other) await page.setViewportSize(WINDOWS[other])
  await page.goto(query && `?${query}`)
  await expect(page.locator(other ? WINDOWS[other].shows : '.chat-window')).toBeVisible()
  // Nothing animates but what scrolling drives: even an animation that is over can leave its text on a layer of its
  // own, where it is drawn a little differently.
  await page.evaluate(() => {
    for (const sheet of document.styleSheets) {
      for (let i = sheet.cssRules.length - 1; i >= 0; i--) {
        const rule = sheet.cssRules[i]
        if (rule instanceof CSSKeyframesRule && rule.name !== 'edge-shown') sheet.deleteRule(i)
      }
    }
    return document.fonts.ready
  })
  // A step starts on a full window, whichever computer answered first.
  await settled(page)
}

/** What picking an item of the menu bar sends the window. */
export const menuCommand = (page: Page, command: WindowCommand) => page.evaluate((detail) => dispatchEvent(new CustomEvent('menu-command', { detail })), command)

/** What a right-click in the text field that has the focus sends the window. */
export const textMenu = (page: Page, target: TextMenuTarget) => page.evaluate((detail) => dispatchEvent(new CustomEvent('text-menu', { detail })), target)

/** Shows the window `width` by `height`, in texts of `size` and in `language` (the settings' names, lib/prefs.ts). */
export async function show(page: Page, { width, height = 800, size = 12, language = 'en' }: { width: number; height?: number; size?: number; language?: string }) {
  await page.setViewportSize({ width, height })
  await page.evaluate((prefs) => {
    for (const [key, value] of Object.entries(prefs)) {
      const newValue = JSON.stringify(value)
      localStorage.setItem(key, newValue)
      window.dispatchEvent(new StorageEvent('storage', { key, newValue }))
    }
  }, { conversationFontSize: size, appLanguage: language })
  await settled(page)
}

/** Lets everything that is still to happen happen: what is due within a second, then whatever that moves. */
export async function settled(page: Page) {
  await page.clock.runFor(1000)
  await page.evaluate(async () => {
    const places = () => [...document.querySelectorAll('span[data-symbol]')].map((icon) => Object.values(icon.getBoundingClientRect().toJSON()).join()).join('\n')
    for (let still = 0, before = places(); still < 5;) {
      await new Promise(requestAnimationFrame)
      const now = places()
      still = now === before ? still + 1 : 0
      before = now
    }
  })
}

/** Takes the picture `<name>.png` of the whole window. */
export async function picture(page: Page, name: string) {
  // Nothing under the pointer: a hovered row looks different. Only once the page stands still: what a click brought under
  // the pointer is hovered from the next frame on, and a menu puts out its lit row only when the pointer leaves a row.
  await settled(page)
  await page.mouse.move(0, 0)
  await settled(page)
  await page.evaluate(async () => {
    const icons = [...document.querySelectorAll<HTMLElement>('span[data-symbol]')]
    for (const icon of icons) {
      // Drawn smaller or larger than it is laid out (on that canvas): a size, and so a file name, of its own.
      const drawn = icon.getBoundingClientRect().width
      if (Math.abs(drawn - icon.offsetWidth) > 0.1) icon.style.maskImage = icon.style.maskImage.replace('")', `-${drawn.toFixed(2)}")`)
    }
    const files = new Set(icons.flatMap((icon) => /"(.+)"/.exec(icon.style.maskImage)?.[1] ?? []))
    await Promise.all([...files].map(async (src) => {
      const image = new Image()
      image.src = src
      await image.decode()
    }))
  })
  await expect(page).toHaveScreenshot(`${name}.png`)
}
