import { test, expect, type Locator, type Page } from '@playwright/test'
import { animationsDone, api, attach, hostAuth, openDetails, sandbox } from './sandbox.ts'

type Fallback = { backend: string }

/** Holds `row` by its number and lets go over `target`'s far half. */
async function dragOnto(page: Page, row: Locator, target: Locator, down: boolean) {
  const from = await row.locator('.fallback-number').boundingBox()
  const to = await target.boundingBox()
  if (!from || !to) throw new Error('row not laid out')
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2)
  await page.mouse.down()
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2 + (down ? 6 : -6))
  await page.mouse.move(from.x + from.width / 2, down ? to.y + to.height * 0.8 : to.y + to.height * 0.2, { steps: 8 })
  await page.mouse.up()
}

// A fallback is held and dragged into another place, or moved with Alt+↑/↓ from the focused row; Escape puts it back.
// Five of them: a bot has as many as the user likes.
test('fallbacks are dragged or moved with the keyboard into another place', async () => {
  const { browser, page } = await attach()
  const name = `Fallback reorder e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'kimi', connectors: [], skills: [], notify: false,
      fallbacks: [
        { backend: 'codex', model: null, modelOptions: {} },
        { backend: 'gemini', model: null, modelOptions: {} },
        { backend: 'grok', model: null, modelOptions: {} },
        { backend: 'droid', model: null, modelOptions: {} },
        { backend: 'qwen', model: null, modelOptions: {} },
      ],
    })
    botId = bot.id
    const saved = async () => (await api<{ bot: { fallbacks: Fallback[] } }>(page, 'updateBot', { id: bot.id })).bot.fallbacks.map((f) => f.backend)

    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, 'Settings')
    const rows = panel.locator('.fallback-row')
    await expect(rows).toHaveCount(5)
    await expect(panel.getByText('Drag to reorder.')).toBeVisible()
    // + still offers more past three.
    await expect(panel.getByRole('button', { name: 'Add fallback' })).toBeVisible()

    // The fifth taken out, then the fourth dragged above the first: it's first, and the numbers follow.
    await rows.nth(4).getByRole('button', { name: 'Remove' }).click()
    await expect.poll(saved).toEqual(['codex', 'gemini', 'grok', 'droid'])
    await dragOnto(page, rows.nth(3), rows.nth(0), false)
    await expect.poll(saved).toEqual(['droid', 'codex', 'gemini', 'grok'])
    await expect(rows.nth(0).locator('.fallback-number')).toHaveText('1')
    await expect(rows.nth(3).locator('.fallback-number')).toHaveText('4')
    await rows.nth(0).getByRole('button', { name: 'Remove' }).click()
    await expect.poll(saved).toEqual(['codex', 'gemini', 'grok'])
    await dragOnto(page, rows.nth(2), rows.nth(0), false)
    await expect.poll(saved).toEqual(['grok', 'codex', 'gemini'])
    await expect(rows.nth(0).locator('.model-picker-field')).toContainText('Grok')
    // The drop opened nothing it was let go over.
    await expect(page.locator('.model-picker')).toHaveCount(0)

    // Alt+↓ on the focused row, twice: it keeps its focus as it moves.
    await rows.nth(0).focus()
    await page.keyboard.press('Alt+ArrowDown')
    await expect.poll(saved).toEqual(['codex', 'grok', 'gemini'])
    await page.keyboard.press('Alt+ArrowDown')
    await expect.poll(saved).toEqual(['codex', 'gemini', 'grok'])

    // Escape while held puts it back.
    await animationsDone(rows)
    const held = panel.locator(`[data-fallback-row="${await rows.nth(0).getAttribute('data-fallback-row')}"]`)
    const box = await held.locator('.fallback-number').boundingBox()
    if (!box) throw new Error('row not laid out')
    await page.mouse.move(box.x + 4, box.y + 4)
    await page.mouse.down()
    await page.mouse.move(box.x + 4, box.y + 120, { steps: 8 })
    await expect(held).toHaveClass(/held/)
    await page.keyboard.press('Escape')
    await expect(held).not.toHaveClass(/held/)
    await page.mouse.up()
    await expect(rows.nth(0).locator('.model-picker-field')).toContainText('Codex')
    expect(await saved()).toEqual(['codex', 'gemini', 'grok'])
    // The row slides back into its place: clicked while it still moves, another row can be under the pointer, and
    // Playwright then scrolls the panel to retry.
    await animationsDone(rows)

    // Drag-selecting in a row's model panel (a portal inside the row) lifts nothing.
    await rows.nth(0).locator('.model-picker-field').click()
    const search = page.locator('.model-picker .model-picker-search')
    const field = await search.boundingBox()
    if (!field) throw new Error('model panel not laid out')
    await page.mouse.move(field.x + 10, field.y + field.height / 2)
    await page.mouse.down()
    await page.mouse.move(field.x + 60, field.y + field.height / 2, { steps: 6 })
    await expect(panel.locator('.fallback-row.held')).toHaveCount(0)
    await page.mouse.up()
    await expect(page.locator('.model-picker')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.locator('.model-picker')).toHaveCount(0)

    // The list changing elsewhere while a row is held (another device took one out) keeps the rest when it's let go.
    const again = await held.locator('.fallback-number').boundingBox()
    if (!again) throw new Error('row not laid out')
    await page.mouse.move(again.x + 4, again.y + 4)
    await page.mouse.down()
    await page.mouse.move(again.x + 4, again.y + 20, { steps: 4 })
    await expect(held).toHaveClass(/held/)
    // Another device's save: straight to the host, not through this window.
    const added = await fetch(`http://127.0.0.1:${sandbox().port}/api/updateBot`, {
      method: 'POST',
      headers: { ...hostAuth(), 'content-type': 'application/json' },
      body: JSON.stringify({ id: bot.id, fallbacks: ['codex', 'gemini'].map((backend) => ({ backend, model: null, modelOptions: {} })) }),
    })
    expect(added.ok).toBe(true)
    await expect(rows).toHaveCount(2)
    await page.mouse.move(again.x + 4, again.y + 120, { steps: 8 })
    await page.mouse.up()
    await expect(rows).toHaveCount(2)
    // eslint-disable-next-line no-restricted-syntax -- checks a save does NOT come: the form autosaves 600 ms after a change
    await page.waitForTimeout(1000)
    expect(await saved()).toEqual(['codex', 'gemini'])
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
