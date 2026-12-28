import { test, expect } from '@playwright/test'
import { attach, e2eModule } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = e2eModule('value-row-fixture.tsx')

/** Every row's label, note and value, where their text is drawn (not their boxes, which text can run out of). */
const drawn = () => [...document.querySelectorAll('.e2e-value-row .value-row')].map((row) => {
  const box = (element: Element) => {
    const range = document.createRange()
    range.selectNodeContents(element)
    const text = range.getBoundingClientRect()
    // An ellipsis cuts the text at its box.
    const right = element.classList.contains('truncate') ? element.getBoundingClientRect().right : text.right
    return { left: text.left, right, top: text.top, bottom: text.bottom }
  }
  const label = [...row.firstElementChild!.children].map(box)
  return {
    label: { right: Math.max(...label.map((l) => l.right)), bottom: Math.max(...label.map((l) => l.bottom)) },
    value: box(row.querySelector('.value-row-text')!),
    rowRight: row.getBoundingClientRect().right,
  }
})

/** How many lines a text takes: its element is one box however often the text wraps. */
const lines = (element: Element) => {
  const range = document.createRange()
  range.selectNodeContents(element)
  return new Set([...range.getClientRects()].map((rect) => rect.top)).size
}

/** How many lines each word of a text takes: more than one is a word broken in the middle. */
const wordLines = (element: Element) => [...element.textContent!.matchAll(/\S+/g)].map((word) => {
  const range = document.createRange()
  range.setStart(element.firstChild!, word.index)
  range.setEnd(element.firstChild!, word.index + word[0].length)
  return range.getClientRects().length
})

for (const width of [520, 360]) {
  test(`a long path, host name or address never runs over what is beside it in a ${width} px sheet`, async () => {
    const { browser, page } = await attach()
    try {
      const path = await page.evaluate(async ([module, width]) => {
        const { mount, PATH } = await import(module) as typeof import('./value-row-fixture.tsx')
        ;(window as unknown as { unmountRows: () => void }).unmountRows = mount(width)
        return PATH
      }, [fixture, width] as const)
      const rows = page.locator('.e2e-value-row .value-row')
      await expect(rows).toHaveCount(5)
      await expect(rows.first()).toContainText(path)
      for (const row of await page.evaluate(drawn)) {
        // Beside its label, or on the lines under it where that leaves too little room.
        if (row.value.top < row.label.bottom - 0.5) expect(row.label.right).toBeLessThanOrEqual(row.value.left)
        expect(row.value.right).toBeLessThanOrEqual(row.rowRight + 0.5)
      }
      // The button after a cut path keeps its place and size, and the label its line.
      const folder = await rows.last().evaluate((row) => {
        const box = (selector: string) => row.querySelector(selector)!.getBoundingClientRect()
        return { row: row.getBoundingClientRect().right, value: box('.value-row-text'), copy: box('button') }
      })
      expect(folder.value.width).toBeGreaterThan(60)
      expect(folder.copy.left).toBeGreaterThanOrEqual(folder.value.right)
      expect(folder.copy.right).toBeLessThanOrEqual(folder.row + 0.5)
      expect(folder.copy.width).toBe(24)
      expect(await rows.last().getByText("Bot's folder", { exact: true }).evaluate(lines)).toBe(1)
      // A short value keeps its words whole beside a long note.
      expect(await rows.filter({ hasText: 'Sign-in' }).locator('.value-row-text').evaluate(wordLines)).toEqual([1, 1])
    } finally {
      await page.evaluate(() => (window as unknown as { unmountRows?: () => void }).unmountRows?.())
      await browser.close()
    }
  })
}
