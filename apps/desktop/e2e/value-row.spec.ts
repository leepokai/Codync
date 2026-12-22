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
    return { left: text.left, right }
  }
  const label = [...row.firstElementChild!.children].map(box)
  return { labelRight: Math.max(...label.map((l) => l.right)), value: box(row.lastElementChild!), rowRight: row.getBoundingClientRect().right }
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
      await expect(rows).toHaveCount(3)
      await expect(rows.first()).toContainText(path)
      for (const row of await page.evaluate(drawn)) {
        expect(row.labelRight).toBeLessThanOrEqual(row.value.left)
        expect(row.value.right).toBeLessThanOrEqual(row.rowRight + 0.5)
      }
    } finally {
      await page.evaluate(() => (window as unknown as { unmountRows?: () => void }).unmountRows?.())
      await browser.close()
    }
  })
}
