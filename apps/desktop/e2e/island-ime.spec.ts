import { test, expect } from '@playwright/test'
import { resolve } from 'node:path'
import { attach } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = `/@fs${resolve(__dirname, 'island-message-fixture.tsx')}`

// Korean 2-Set typing 한글: each key press updates the syllable being composed (#761).
const steps = ['ㅎ', '하', '한', '한ㄱ', '한그', '한글']

test('the notch message field composes Korean syllables (#761)', async () => {
  const { browser, page } = await attach()
  try {
    await page.evaluate(async (path) => {
      const { mount } = await import(path) as typeof import('./island-message-fixture.tsx')
      const w = window as unknown as { unmountIsland: () => void; islandResets: { count: number } }
      w.islandResets = { count: 0 }
      w.unmountIsland = mount(w.islandResets)
    }, fixture)
    const field = page.locator('.e2e-island-message input')
    await field.focus()
    const cdp = await page.context().newCDPSession(page)
    const seen: string[] = []
    for (const text of steps) {
      await cdp.send('Input.imeSetComposition', { text, selectionStart: text.length, selectionEnd: text.length })
      await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => r(null))))
      seen.push(await field.inputValue())
    }
    // The field shows the syllable being composed at every step, not jamo left behind by a reset.
    expect(seen).toEqual(steps)
    await cdp.send('Input.insertText', { text: '한글' })
    await expect(field).toHaveValue('한글')
    // Nor did its failure event fire.
    expect(await page.evaluate(() => (window as unknown as { islandResets: { count: number } }).islandResets.count)).toBe(0)
  } finally {
    await page.evaluate(() => (window as unknown as { unmountIsland?: () => void }).unmountIsland?.())
    await browser.close()
  }
})
