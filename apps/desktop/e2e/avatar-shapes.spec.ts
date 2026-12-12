import { expect, test } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { attach, useEnglish } from './sandbox.ts'

useEnglish()

const theme = readFileSync(join(__dirname, '../src/renderer/lib/theme.ts'), 'utf8')
const listed = theme.match(/export const AVATAR_SHAPES = \[([\s\S]*?)\]/)?.[1] ?? ''
const shapes = [...listed.matchAll(/'([a-z]+)'/g)].map((match) => match[1])

test('the avatar picker offers every shape in the catalog', async () => {
  const { browser, page } = await attach()
  try {
    await page.getByRole('button', { name: 'New', exact: true }).filter({ visible: true }).click()
    await page.getByRole('menuitem', { name: 'New bot' }).click()
    const sheet = page.locator('.create-sheet')
    await expect(sheet).toBeVisible()
    const picker = sheet.locator('.swatch-row').first()
    await expect(picker.getByRole('button')).toHaveCount(shapes.length)
    for (const shape of shapes) await expect(picker.getByRole('button', { name: `${shape} shape` })).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('avatar-shape-picker.png') })
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await browser.close()
  }
})
