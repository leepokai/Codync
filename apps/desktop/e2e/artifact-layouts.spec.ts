import { test, expect } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { bottomInsetMessage, viewerInsetMarkup } from '../src/shared/artifact-viewer-inset.ts'
import { api, artifactBot, attach } from './sandbox.ts'

const root = resolve(__dirname, '../../..')
const file = (path: string) => readFileSync(join(root, path), 'utf8')
/** The ways a page can be built, each with a `#last` at its end, `gap` pixels above the message box: in view, or in a `long` page once it is scrolled there. */
const fixture = JSON.parse(file('docs/reference/fixtures/artifact-pages.json')) as {
  style: string
  pages: { name: string; style?: string; body: string; gap?: number; long?: boolean; quirks?: boolean }[]
}
const script = file('apps/ios/Kit/Sources/CodyncUI/Resources/ArtifactPage/artifact-page.js')
// An old Android WebView knows neither `lvh` (Chromium 108) nor `:where` (88), as no engine knows these.
const oldEngine = script.replaceAll('lvh', 'zzh').replaceAll(':where', ':zzwhere')
const pages = [
  ...fixture.pages.map((page) => ({ ...page, script })),
  ...fixture.pages.filter((page) => page.name === 'an app of height 100vh').map((page) => ({ ...page, name: `${page.name}, in an old engine`, script: oldEngine })),
]

// The viewer's script keeps each kind of page clear of its header and message box. In frames of their own inside a real
// viewer's artifact, where scripts run as they do in it.
test('every kind of page keeps its end clear of the message box', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const name = `Artifact layouts ${Date.now()}`
    const bot = await artifactBot(page, name)
    botId = bot.id
    await api(page, 'send', { botId, text: 'make-artifact' })
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.artifact-card').last().click()
    const artifact = page.locator('.artifact-layer iframe').contentFrame()
    await expect(artifact.locator('h1')).toHaveText('Weekly report')
    for (const { name: layout, style = '', body, gap = 0, long = false, quirks = false, script } of pages) {
      const html = `${quirks ? '' : '<!doctype html>'}${viewerInsetMarkup(script, 60, 66)}<html><head><style>${fixture.style}${style}</style></head><body>${body}</body></html>`
      await artifact.locator('body').evaluate((el, srcdoc) => {
        el.replaceChildren(Object.assign(document.createElement('iframe'), { srcdoc, width: '600', height: '500' }))
      }, html)
      const end = artifact.locator('iframe').contentFrame().locator('#last')
      const room = (scroll = true) => end.evaluate(async (el, scroll) => {
        if (scroll) window.scrollTo(0, 1e6)
        await new Promise((next) => requestAnimationFrame(() => requestAnimationFrame(next)))
        return Math.round(innerHeight - el.getBoundingClientRect().bottom)
      }, scroll)
      const cover = (height: number) => end.evaluate((_, message) => window.postMessage(message, '*'), bottomInsetMessage(height))
      if (!long) await expect.poll(() => room(false), `${layout}, as it opens`).toBe(66 + gap)
      await expect.poll(() => room(), `${layout}, under the button`).toBe(66 + gap)
      await cover(200)
      await expect.poll(() => room(), `${layout}, under the open box`).toBe(200 + gap)
      // Without scrolling: a page at its end stays there while the box folds away.
      await cover(66)
      await expect.poll(() => room(false), `${layout}, folded again`).toBe(66 + gap)
      const top = () => end.evaluate(async () => {
        window.scrollTo(0, 0)
        await new Promise((next) => requestAnimationFrame(next))
        return document.body.firstElementChild!.getBoundingClientRect().top
      })
      expect(await top(), `${layout}: it starts below the header`).toBeGreaterThanOrEqual(60)
    }
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
