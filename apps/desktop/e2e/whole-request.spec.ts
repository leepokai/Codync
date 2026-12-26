import { test, expect, type Locator } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow, setViewport } from './sandbox.ts'
import { textProblems } from './screenshots/text-fit.ts'

// A scripted agent that asks to run a command of 60 lines that changes a file by 120
// (host/tests/fixtures/long_request_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/long_request_agent.py')

/** Whether the well holding `line` shows it once it is scrolled to its end, and none of its lines runs out sideways. */
const reaches = (line: Locator) =>
  line.evaluate((el) => {
    const box = el.closest('.whole-box-scroll')!
    const more = box.scrollHeight > box.clientHeight
    box.scrollTop = box.scrollHeight
    const inside = box.getBoundingClientRect()
    return { more, bottom: el.getBoundingClientRect().bottom <= inside.bottom + 1, sideways: box.scrollWidth > box.clientWidth }
  })

test('a waiting approval card shows the whole command and the whole change, and says when a part scrolls', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  let botId: string | undefined
  try {
    await setViewport(cdp, 900, 900)
    const name = `Whole request e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await rosterRow(page, name).click()
    await api(page, 'send', { botId, text: 'go' })

    const card = page.locator('.permission-card')
    const command = card.locator('pre.code-box-text')
    await expect(command).toContainText('echo step-1\n')
    await expect(command).toContainText('echo last-command-line')
    await expect(card.getByText('+last-changed-line')).toHaveCount(1)
    await expect(card.locator('.diff-line')).toHaveCount(120)
    await expect(card.getByText('/srv/sample/docs/notes.txt')).toBeVisible()
    await expect(card.getByText('Rebuild the sample notes')).toBeVisible()
    await expect(card.getByText('Scroll to see all of it')).toHaveCount(2)
    await page.screenshot({ path: test.info().outputPath('whole-request.png') })
    expect(await reaches(command)).toEqual({ more: true, bottom: true, sideways: false })
    expect(await reaches(card.getByText('+last-changed-line'))).toEqual({ more: true, bottom: true, sideways: false })

    await card.getByRole('button', { name: 'Allow' }).click()
    await expect(page.locator('.chat-row', { hasText: 'Answered: allow' })).toBeVisible()
    // Answered, the short answer stands whole beside the long command where the window is narrowest, and the line opens
    // to the same.
    await setViewport(cdp, 688, 900)
    await expect.poll(() => textProblems(page, '.request-line')).toEqual([])
    await page.locator('.request-line').last().click()
    await expect(page.locator('.request-detail .diff-line')).toHaveCount(120)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})

test('the notch island offers the conversation of a request that says more than its line', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  const showIsland = (on: boolean) => page.evaluate((shown) => window.codync.island.setEnabled(shown), on)
  try {
    test.skip(!(await page.evaluate(() => window.codync.island.supported)), 'No notch island on Wayland.')
    await showIsland(true)
    const islandPage = () => page.context().pages().find((p) => p.url().includes('island'))
    await expect.poll(() => Boolean(islandPage()), { timeout: 15_000 }).toBe(true)
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: `Island request e2e ${Date.now()}`, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'go' })
    const card = page.locator('.permission-card')
    await expect(card).toHaveCount(0)
    await islandPage()!.locator('.island-buttons').getByRole('button', { name: 'Open conversation' }).click({ timeout: 20_000 })
    await expect(card.getByText('Rebuild the sample notes')).toBeVisible()
  } finally {
    await showIsland(false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
