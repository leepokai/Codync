import { test, expect, type Page } from '@playwright/test'
import { api, attach, openPage, standIn, steerBot, withPrefs } from './sandbox.ts'

/** The roster rows' titles ("<bot> · <computer>"), top to bottom. */
const rows = (page: Page) => page.locator('[data-roster-row]').evaluateAll((all) => all.map((row) => row.getAttribute('title') ?? ''))

/**
 * Selects the row `label` as a click does. A reorder slides the rows into place (`useSlide`, 420 ms): clicked
 * mid-slide, the pointer can land on the row sliding past it, and Alt+↑/↓ then moves that one. So the click waits
 * for the list to hold still, and the row must read selected before any key.
 */
async function select(page: Page, label: string) {
  const row = page.locator(`[data-roster-row][title="${label}"]`)
  await page.evaluate(() => Promise.all(document.getAnimations()
    .filter((a) => ((a.effect as KeyframeEffect | null)?.target as Element | null)?.closest('[data-roster-row]'))
    .map((a) => a.finished)))
  await row.click()
  await expect(row).toHaveAttribute('aria-current', 'true')
}

/** Drags row `held` onto row `target` with the pointer, as a person would. */
async function drag(page: Page, held: string, target: string) {
  const from = (await page.locator(`[data-roster-row][title="${held}"]`).boundingBox())!
  const to = (await page.locator(`[data-roster-row][title="${target}"]`).boundingBox())!
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2)
  await page.mouse.down()
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 12 })
  await page.mouse.up()
}

test('with Group by computer off, a bot drags between another computer\'s bots and stays there', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [first, second] = [`Merged one ${stamp}`, `Merged two ${stamp}`]
  const ids: string[] = []
  const restore = await withPrefs(page, { botsByComputer: false, botsByStatus: false, mergedBotOrder: [] })
  try {
    for (const name of [first, second]) ids.push((await steerBot(page, name, 1)).id)
    await api(page, 'reorderBots', { ids })
    // A pinned bot: each band interleaves apart, so the pins on top don't take the other band's slots.
    await api(page, 'updateBot', { id: ids[0], pinned: true })
    await openPage(page, 'Bots')
    await standIn(page, true)
    const shown = async () => (await rows(page)).filter((label) => label.startsWith(`${first} · `))
    await expect.poll(async () => (await shown()).length).toBe(2)
    const here = (await shown()).find((label) => !label.endsWith('Other Mac'))!.replace(`${first} · `, '')
    const [localFirst, localSecond] = [`${first} · ${here}`, `${second} · ${here}`]
    const [otherFirst, otherSecond] = [`${first} · Other Mac`, `${second} · Other Mac`]
    // Nothing saved yet: both pins on top, then this computer's bots, then the other's.
    const merged = [localFirst, otherFirst, localSecond, otherSecond]
    const order = async () => (await rows(page)).filter((label) => merged.includes(label))
    await expect.poll(order).toEqual(merged)

    await drag(page, otherSecond, localSecond)
    merged.splice(2, 2, otherSecond, localSecond)
    await expect.poll(order).toEqual(merged)

    // Alt+↓ and Alt+↑ move the selected bot one place among the merged list's bots, past the other computer's.
    await select(page, otherSecond)
    await page.keyboard.press('Alt+ArrowDown')
    await expect.poll(order).toEqual([localFirst, otherFirst, localSecond, otherSecond])
    // The moved row lost focus with its place: select it again.
    await select(page, otherSecond)
    await page.keyboard.press('Alt+ArrowUp')
    await expect.poll(order).toEqual(merged)

    // Grouped again, each computer shows its own order; ungrouped, the interleaving is back.
    await withPrefs(page, { botsByComputer: true })
    await expect.poll(async () => (await rows(page)).filter((label) => label.startsWith(first) || label.startsWith(second)).slice(0, 2)).toEqual([localFirst, localSecond])
    await withPrefs(page, { botsByComputer: false })
    await expect.poll(order).toEqual(merged)
  } finally {
    await standIn(page, false).catch(() => {})
    await restore()
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
