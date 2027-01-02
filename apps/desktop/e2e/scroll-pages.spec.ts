import { test, expect, type Page } from '@playwright/test'
import { api, attach, frames, openDetails, openPage, rosterRow, setViewport, useEnglish, workBot } from './sandbox.ts'

// The sheets and pages page-frame.spec.ts doesn't open that scroll under a title beside them (`ScrollPage` in
// components/PageFrame.tsx): each keeps its spacing, and one too tall for its window fades out once it is scrolled.

useEnglish()

/** `selector` stacks its content `gap` apart and scrolls inside the window, its top edge off at rest and in after. */
async function expectScrollPage(page: Page, selector: string, gap: string) {
  const body = page.locator(`${selector}.scroll-edges`)
  await expect(body).toBeVisible()
  expect(await body.evaluate((el) => getComputedStyle(el).rowGap), selector).toBe(gap)
  // Its sheet still slides in, and a face in it moves for good.
  await expect.poll(() => body.evaluate((el) => el.getBoundingClientRect().bottom - innerHeight), { message: `${selector}: inside the window` }).toBeLessThanOrEqual(0)
  const edge = () => body.evaluate((el) => Number(getComputedStyle(el, '::before').opacity))
  expect(await edge(), `${selector}: off at rest`).toBe(0)
  const room = await body.evaluate((el) => (getComputedStyle(el).overflowY === 'visible' ? 0 : el.scrollHeight - el.clientHeight))
  if (room > 40) {
    await body.evaluate((el) => { el.scrollTop = 40 })
    await frames(page, 2)
    expect(await edge(), `${selector}: in once scrolled`).toBe(1)
  }
  return room
}

test('New bot, New group chat, Import bots, Create template and Connectors & skills scroll under their titles', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Scroll pages e2e ${Date.now()}`
  let botId: string | undefined
  let skillId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await setViewport(cdp, 1280, 420)
    const sheet = page.getByRole('dialog')
    const add = async (item: string) => {
      await page.locator('.sidebar-header').getByRole('button', { name: 'New', exact: true }).click()
      await page.getByRole('menuitem', { name: item }).click()
    }
    const cancel = async () => {
      await page.keyboard.press('Escape')
      await expect(sheet).toHaveCount(0)
    }

    await add('New bot')
    await expectScrollPage(page, '.create-body', '20px')
    await cancel()
    await add('New group chat')
    expect(await expectScrollPage(page, '.create-sheet .card-form', 'normal'), 'long enough to scroll').toBeGreaterThan(40)
    await cancel()
    await add('Import bots…')
    await expectScrollPage(page, '.import-body', '16px')
    await cancel()

    await rosterRow(page, name).click()
    await openDetails(page, 'Details')
    await page.getByRole('button', { name: 'Create template', exact: true }).filter({ visible: true }).first().click()
    await expectScrollPage(page, '.bot-template-body', '16px')
    await cancel()

    skillId = (await api<{ skill: { id: string } }>(page, 'installSkill', { name: `scroll-pages-${Date.now()}`, description: 'Fills the installed page.', instructions: 'Do it.' })).skill.id
    await setViewport(cdp, 1280, 800)
    await openPage(page, 'Extensions')
    await page.locator('.market-installed').click()
    await expectScrollPage(page, '.market-installed-body .market-scroll', 'normal')
  } finally {
    if (skillId) await api(page, 'removeSkill', { id: skillId }).catch(() => {})
    await page.reload().catch(() => {}) // Leaves Extensions, which would cover what the next spec clicks.
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
