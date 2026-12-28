import { expect, type Locator } from '@playwright/test'

/** Every button has its own center, even in a stack of identical bot names. */
export async function expectCenteredRecords(rows: Locator) {
  await expect(rows.first()).toBeVisible()
  await expect.poll(() => rows.evaluateAll((buttons) => Math.max(...buttons.map((button) => {
    const box = button.getBoundingClientRect()
    const column = button.closest('.transcript-content')!.getBoundingClientRect()
    return Math.abs(box.left + box.right - column.left - column.right) / 2
  })))).toBeLessThan(1)
}
