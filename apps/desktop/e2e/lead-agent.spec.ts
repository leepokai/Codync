import { test, expect, type Page } from '@playwright/test'
import { localBots } from './app-model.ts'
import { api, attach, echoBot, openPage, rosterRow, shoot } from './sandbox.ts'

/** The id of the computer's lead as the app has it from the host, if there is one. */
const leadId = async (page: Page) => (await localBots(page)).find((bot) => bot.lead)?.id

test("the lead's menu takes the role away, leaving the computer without a lead until one is picked", async ({}, info) => {
  const { browser, page } = await attach()
  const name = `Lead ${Date.now()}`
  const before = await leadId(page)
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await openPage(page, 'Bots')
    const row = rosterRow(page, name)
    const star = row.getByRole('img', { name: 'Lead agent' })
    const make = page.getByRole('menuitem', { name: 'Make lead agent' })
    const remove = page.getByRole('menuitem', { name: 'Remove as lead agent' })

    await row.click({ button: 'right' })
    await expect(remove).toHaveCount(0)
    await make.click()
    await expect(star).toBeVisible()
    await expect.poll(() => leadId(page)).toBe(botId)

    await row.click({ button: 'right' })
    await expect(make).toHaveCount(0)
    await expect(remove).toContainText('Its routines, like Check in, keep running')
    // The detail stands under the label and leaves it its one line.
    const label = await remove.getByText('Remove as lead agent', { exact: true }).boundingBox()
    const detail = await remove.getByText('Its routines, like Check in, keep running', { exact: true }).boundingBox()
    expect(label?.height).toBeLessThan(30)
    expect(detail?.y).toBeGreaterThan(label?.y ?? Infinity)
    await shoot(page.getByRole('menu').first(), info.outputPath('lead-menu.png'))
    await remove.click()
    await expect(star).toHaveCount(0)
    await expect.poll(() => leadId(page)).toBeUndefined()

    await row.click({ button: 'right' })
    await expect(make).toBeVisible()
    await expect(page.getByRole('menuitem', { name: 'Hide from sidebar' })).toBeVisible()
    await page.keyboard.press('Escape')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (before) await api(page, 'setLead', { botId: before }).catch(() => {})
    await browser.close()
  }
})
