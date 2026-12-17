import { expect, test } from '@playwright/test'
import { join } from 'node:path'
import { api, attach, echoBot, rosterRow, sandbox, setViewport, useEnglish } from './sandbox.ts'

useEnglish()

test("the bot's folder path sits under its description without squeezing or overlapping it", async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Bot folder layout e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    // The report's window width, with the profile sheet open at its fixed narrow width.
    await setViewport(cdp, 812, 812)
    await rosterRow(page, name).click({ button: 'right' })
    await page.getByText('Edit Profile…', { exact: true }).click()
    const sheet = page.locator('.modal-content')
    await sheet.waitFor()
    const own = join(sandbox().home, 'bots', botId, 'workspace')
    const folderRow = sheet.locator('.card-row', { has: page.getByText("Bot's folder", { exact: true }) })
    await folderRow.scrollIntoViewIfNeeded()
    await expect(folderRow.getByText(own, { exact: true })).toBeVisible()

    // Long Windows paths stay inside their own line under the description: they neither squeeze that
    // description into a narrow column nor run across it or under the copy button.
    const detail = folderRow.locator('.detail-note')
    const path = folderRow.getByText(own, { exact: true })
    const copy = folderRow.getByRole('button', { name: 'Copy path' })
    const [detailBox, pathBox, copyBox] = await Promise.all([detail.boundingBox(), path.boundingBox(), copy.boundingBox()])
    expect(detailBox!.width, 'the description keeps the row width').toBeGreaterThan(140)
    expect(pathBox!.y, 'the path sits below the description').toBeGreaterThanOrEqual(detailBox!.y + detailBox!.height - 1)
    expect(Math.abs(pathBox!.x - detailBox!.x), 'the path starts where the description does').toBeLessThan(1)
    expect(pathBox!.x + pathBox!.width, 'the path does not run under Copy path').toBeLessThanOrEqual(copyBox!.x + 1)
    expect(await folderRow.evaluate((el) => el.scrollWidth <= el.clientWidth), 'the row does not overflow horizontally').toBe(true)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
