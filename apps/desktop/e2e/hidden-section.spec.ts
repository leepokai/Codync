import { test, expect } from '@playwright/test'
import { standIn } from './app-model.ts'
import { animationsDone, api, attach, echoBot, openPage, rosterRow, withPrefs } from './sandbox.ts'

test('hidden bots sit in a folded Hidden section at the bottom of the list, open their chat and come back with Unhide', async ({}, info) => {
  const { browser, page } = await attach()
  const name = `Hidden one ${Date.now()}`
  const restore = await withPrefs(page, { openHiddenSections: [], botsByComputer: true })
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await api(page, 'updateBot', { id: botId, hidden: true })
    await openPage(page, 'Bots')

    // Folded by default, with its count; the row is in it, not in the list above.
    const hidden = page.getByRole('region', { name: 'Hidden', exact: true })
    const heading = hidden.locator('[data-section-heading]')
    await expect(heading).toHaveAttribute('aria-expanded', 'false')
    const count = Number(await heading.locator('span').last().textContent())
    expect(count).toBeGreaterThan(0)
    await expect(hidden.locator('[data-roster-row]')).toHaveCount(count)
    await expect(rosterRow(page, name)).toHaveCount(1)
    await expect(hidden.locator('.computer-roster-content')).toHaveAttribute('inert', '')
    await page.locator('.sidebar').screenshot({ path: info.outputPath('hidden-folded.png') })

    // Unfolded, its rows show dimmed; a click opens the bot's chat.
    await heading.click()
    await expect(heading).toHaveAttribute('aria-expanded', 'true')
    await animationsDone(hidden)
    const row = hidden.locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })
    await expect(row).toBeVisible()
    await expect(row).toHaveClass(/dimmed/)
    await row.click()
    await expect(row).toHaveAttribute('aria-current', 'true')
    await page.locator('.sidebar').screenshot({ path: info.outputPath('hidden-unfolded.png') })
    expect(await page.evaluate(() => JSON.parse(localStorage.getItem('openHiddenSections') ?? '[]'))).not.toEqual([])

    // Its menu has Unhide and New session, and nothing that places it in the list.
    await row.click({ button: 'right' })
    await expect(page.getByRole('menuitem', { name: 'New session' })).toHaveCount(1)
    await expect(page.getByRole('menuitem', { name: 'Pin' })).toHaveCount(0)
    await expect(page.getByRole('menuitem', { name: 'Move to section' })).toHaveCount(0)
    await expect(page.getByRole('menuitem', { name: 'Hide from sidebar' })).toHaveCount(0)
    await page.screenshot({ path: info.outputPath('hidden-menu.png') })
    await page.getByRole('menuitem', { name: 'Unhide' }).click()
    await expect(hidden.getByText(name, { exact: true })).toHaveCount(0)
    await expect(rosterRow(page, name)).toHaveCount(1)
    await expect(rosterRow(page, name)).not.toHaveClass(/dimmed/)

    // With several computers, each computer's hidden bots are at the bottom of its own group; merged, once at the bottom.
    await api(page, 'updateBot', { id: botId, hidden: true })
    await standIn(page, true)
    const groups = page.locator('[data-computer-section]')
    await expect(groups.getByRole('region', { name: 'Hidden', exact: true })).toHaveCount(2)
    for (const group of await groups.all()) {
      await expect(group.locator('section[aria-label]').last()).toHaveAttribute('aria-label', 'Hidden')
    }
    await withPrefs(page, { botsByComputer: false })
    await expect(page.getByRole('region', { name: 'Hidden', exact: true })).toHaveCount(1)
    await expect(page.getByRole('region', { name: 'Hidden', exact: true }).locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })).toHaveCount(2)
  } finally {
    await standIn(page, false).catch(() => {})
    await restore()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
