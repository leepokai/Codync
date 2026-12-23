import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { bottomInsetMessage, viewerInsetMarkup } from '../src/shared/artifact-viewer-inset.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

const rows = Array.from({ length: 40 }, (_, row) => `<p>Row ${row}</p>`).join('')
const last = '<button id="last">Last</button>'
const app = `<main>${rows}</main><footer>${last}</footer>`
const appStyle = 'display:flex;flex-direction:column}main{flex:1;overflow:auto}'

/** How pages are built, each with a `#last` at its end: `gap` pixels above the message box once the page is scrolled there. */
const layouts: Record<string, { style?: string; body: string; gap?: number; doctype?: string }> = {
  'a long page': { body: rows + last },
  'a long page in a root as tall as the window': { style: 'html,body{height:100%}', body: rows + last },
  'the same without a doctype': { style: 'html,body{height:100%}', body: rows + last, doctype: '' },
  'a first screen as tall as the window': { style: 'html,body,section{height:100%}', body: `<section></section>${rows}${last}` },
  'an app of height 100%': { style: `html,body{height:100%}body{${appStyle}`, body: app },
  'an app of height 100vh': { style: `body{overflow:hidden}#app{height:100vh;${appStyle}`, body: `<div id="app">${app}</div>` },
  'an app of height 100dvh': { style: `body{height:100dvh;overflow:hidden;${appStyle}`, body: app },
  'an app below its own header': { style: `body{overflow:hidden}header{height:64px}#app{height:calc(100vh - 64px);${appStyle}`, body: `<header></header><div id="app">${app}</div>` },
  'a height in the element itself': { style: 'body{overflow:hidden}#last{position:absolute;bottom:0}', body: `<div style="height:100vh;position:relative">${last}</div>` },
  'a root of at least the window': { style: 'html{min-height:100%;display:flex}body{flex:1;align-self:stretch;position:relative}#last{position:absolute;bottom:0}', body: last },
  'a button pinned to the window': { style: '#last{position:fixed;right:0;bottom:0}', body: rows + last },
  'a pinned button with a margin': { style: '#last{position:fixed;right:24px;bottom:24px}', body: rows + last, gap: 24 },
  'a pinned button that glides': { style: '#last{position:fixed;right:0;bottom:0;transition:all 0.3s}', body: rows + last },
  'a bar stuck to the bottom': { style: '#last{position:sticky;bottom:0}', body: rows + last },
  'a side bar as tall as the window': { style: 'nav{position:fixed;top:0;left:0;width:99px;height:100vh}#last{position:absolute;bottom:0}', body: `<nav>${last}</nav>${rows}` },
  'a stage placed from the window': { style: '#stage{position:absolute;top:0;left:0;width:100%;height:100%}#last{position:absolute;bottom:0}', body: `<div id="stage">${last}</div>` },
  'a stage pinned on all sides': { style: `#stage{position:fixed;inset:0;${appStyle}`, body: `<div id="stage">${app}</div>` },
  'a style that arrives later': { body: `<div id="app">${app}</div><script>addEventListener('load', () => {
    document.head.append(Object.assign(document.createElement('style'), { textContent: 'body{overflow:hidden}#app{height:100vh;${appStyle}' }))
  })</script>` },
  'a page that grows': { style: 'html,body{height:100%}', body: `<details><summary>More</summary>${rows}</details>${last}<script>addEventListener('load', () => { document.querySelector('details').open = true })</script>` },
}

// Chromium has no obscured inset, so the viewer's own markup keeps each kind of page clear of its header and message box
// (`viewerInsetMarkup`, which Android's app has a copy of). In frames of their own inside a real viewer's artifact, where
// scripts run as they do in it.
test('every kind of page keeps its end clear of the message box', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const name = `Artifact layouts ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'make-artifact' })
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.artifact-card').last().click()
    const artifact = page.locator('.artifact-layer iframe').contentFrame()
    await expect(artifact.locator('h1')).toHaveText('Weekly report')
    for (const [layout, { style = '', body, gap = 0, doctype = '<!doctype html>' }] of Object.entries(layouts)) {
      const html = `${doctype}${viewerInsetMarkup(60, 66)}<html><head><style>*{box-sizing:border-box}body{margin:0}#last{display:block;height:40px}${style}</style></head><body>${body}</body></html>`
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
