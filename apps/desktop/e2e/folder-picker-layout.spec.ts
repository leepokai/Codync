import { test, expect, type CDPSession, type Page } from '@playwright/test'
import { mkdirSync, mkdtempSync, realpathSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { api, attach, echoBot, openDetails } from './sandbox.ts'

// Choose workspace on a folder with many subfolders: the search field keeps its height, the folders scroll inside
// their bordered box (never spilling over the footer), and the footer's Cancel and answer share one row, each filled.
// Checked in a small and a large window; `FOLDER_SHOTS=<dir>` also saves the sheet in each.
async function setViewport(cdp: CDPSession, width: number, height: number) {
  await cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  await new Promise((done) => setTimeout(done, 300))
}

async function checkLayout(page: Page, shot: string) {
  const picker = page.locator('.workspace-picker')
  const search = picker.locator('.search-field')
  const list = picker.locator('.workspace-list')
  const footer = page.locator('.workspace-footer')
  await expect(list.locator('.workspace-row.directory')).toHaveCount(40)
  const dir = process.env.FOLDER_SHOTS
  if (dir) {
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.waitForTimeout(200) // fills fade between schemes
      await page.screenshot({ path: join(dir, `${shot}-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })
  }
  const [s, l, f] = [await search.boundingBox(), await list.boundingBox(), await footer.boundingBox()]
  if (!s || !l || !f) throw new Error('The picker is not laid out.')
  expect(s.height, 'the search field keeps its height').toBeGreaterThanOrEqual(31)
  expect(l.y + l.height, 'the folders end above the footer').toBeLessThanOrEqual(f.y + 1)
  expect(l.height, 'the folders keep room to scroll').toBeGreaterThanOrEqual(90)
  // The rows scroll inside the box: none is drawn past its bottom edge.
  expect(await list.evaluate((el) => el.scrollHeight > el.clientHeight && getComputedStyle(el).overflowY === 'auto')).toBe(true)
  const last = await list.locator('.workspace-row.directory').last().boundingBox()
  expect(await list.evaluate((el) => el.getBoundingClientRect().bottom), 'rows are clipped to the box').toBeLessThan(last!.y + last!.height)
  // The sheet itself fits in the window.
  const sheet = await page.locator('.modal-content').boundingBox()
  expect(sheet!.y + sheet!.height).toBeLessThanOrEqual(page.viewportSize()?.height ?? Infinity)
  // Footer: Cancel first, both on their own fill, one row, the same height.
  const cancel = footer.getByRole('button', { name: 'Cancel', exact: true })
  const use = footer.getByRole('button', { name: 'Use this folder', exact: true })
  const [c, u] = [await cancel.boundingBox(), await use.boundingBox()]
  expect(Math.abs(c!.y - u!.y)).toBeLessThan(1)
  expect(Math.abs(c!.height - u!.height)).toBeLessThan(1)
  expect(c!.x + c!.width).toBeLessThanOrEqual(u!.x)
  expect(await cancel.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe('rgba(0, 0, 0, 0)')
}

test('Choose workspace keeps its field, scrolls its folders inside their box and fits the window', async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Folder picker e2e ${Date.now()}`
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'codync-folders-')))
  for (let i = 0; i < 40; i++) mkdirSync(join(root, `project-${String(i).padStart(2, '0')}`))
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).first().click()
    const details = await openDetails(page, 'Settings')
    await details.getByRole('button', { name: 'Add project' }).click()
    const browse = page.getByRole('button', { name: 'Browse other folders' })
    if (await browse.isVisible()) await browse.click()
    await page.getByRole('button', { name: 'Enter folder path' }).click()
    await page.getByRole('textbox', { name: 'Folder path' }).fill(root)
    await page.getByRole('button', { name: 'Go to folder' }).click()

    for (const [w, h] of [[1400, 1000], [820, 560], [720, 460]] as const) {
      await setViewport(cdp, w, h)
      await checkLayout(page, `${w}x${h}`)
    }
    await page.locator('.workspace-footer').getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(page.locator('.workspace-picker')).toHaveCount(0)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(root, { recursive: true, force: true })
    await browser.close()
  }
})
