import { expect } from '@playwright/test'
import { show, test, visit } from './demo.ts'
import { screens } from './screens.ts'
import { isCut, runsOut } from '../../src/renderer/lib/cut-text.ts'

test('a text cut short reads whole in its tooltip, one its button has no room for in the button\'s', async ({ page }) => {
  // The last message of a chat; its bot's name is in the row's own tooltip already.
  const [name, last] = [0, 1].map((i) => page.locator('.bot-row', { hasText: 'Atlas' }).locator('.truncate').nth(i))
  for (const text of [name!, last!]) expect(await text.evaluate(isCut)).toBe(true)
  await last!.hover()
  await expect(last!).toHaveAttribute('title', (await last!.textContent())!)
  await name!.hover()
  await expect(last!).not.toHaveAttribute('title')
  await expect(name!).not.toHaveAttribute('title')

  // Beside three choices the model's name has no room at all: its button is a picture.
  await screens['thread-new']!(page)
  await show(page, { width: 688 })
  const model = page.locator('.composer .thread-option[title="Model"]')
  const running = await model.locator('.truncate-first').textContent()
  await model.hover()
  await expect(page.locator('.composer .thread-option', { has: page.getByText(running!, { exact: true }) })).toHaveAttribute('title', `Model\n${running}`)
})

test('a hint its field has no room for reads whole in the tooltip, a password typed there never', async ({ page }) => {
  await screens['memory-yours']!(page)
  await show(page, { width: 985, size: 18 })
  const field = page.getByPlaceholder('Password or op:// reference')
  await field.hover()
  await expect(field).toHaveAttribute('title', 'Password or op:// reference')
  await field.fill('a password far longer than the field it is typed in')
  await page.mouse.move(0, 0)
  await field.hover()
  await expect(field).not.toHaveAttribute('title')
})

test('a cut text that has a tooltip of its own keeps it, with the whole text under it', async ({ page }) => {
  // A computer's line in its network: its role and how many bots, whose names are its tooltip. No window is narrow
  // enough to cut it in the story, so its column is.
  await screens.network!(page)
  const line = page.locator('.settings-row .truncate[title]').first()
  const names = (await line.getAttribute('title'))!
  await line.evaluate((el) => { el.parentElement!.style.maxWidth = '6em' })
  expect(await line.evaluate(isCut)).toBe(true)
  await line.hover()
  await expect(line).toHaveAttribute('title', `${names}\n${await line.textContent()}`)
  await page.mouse.move(0, 0)
  await expect(line).toHaveAttribute('title', names)
})

test('what a button only reads out is no text that runs out of it', async ({ page }) => {
  // The names of three choices in a narrow box, each a picture alone.
  await screens['thread-new']!(page)
  await show(page, { width: 688 })
  const choices = page.locator('.composer .thread-option')
  await expect(choices.first()).toBeVisible()
  for (const choice of await choices.all()) expect(await choice.evaluate(runsOut), await choice.getAttribute('title') ?? '').toBe(false)
  // The island's usage meter: its bar says its percent to a screen reader.
  await visit(page, undefined, 'island')
  expect(await page.locator('.island-meter').evaluate(runsOut)).toBe(false)
  // A text that does run out still counts.
  await page.locator('.island-meter').evaluate((meter: HTMLElement) => {
    meter.querySelector('.island-meter-value')!.textContent = 'a percent far wider than its meter'
    meter.style.width = '60px'
  })
  expect(await page.locator('.island-meter').evaluate(runsOut)).toBe(true)
})
