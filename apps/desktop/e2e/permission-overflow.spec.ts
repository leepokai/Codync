import { test, expect, type Locator } from '@playwright/test'
import { readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// The scripted approval agent (host/tests/fake_agent.py), with its request title and answer replaced by the kind of
// long unbroken Windows paths agents put in folder trust requests.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fake_agent.py')
const longPath = '~\\.codync\\worktrees\\57af40ee-7585-4ab5-89c1-a85f9684ca46\\35a3bece-8238-4de8-8f4e-99b06c507dd9'
const longTitle = `Add the folder ${longPath}`
const longOutcome = `Yes, trust ${longPath}`

/** Where the row, its text, outcome and chevron end; whether the text is ellipsized and nothing overflows the row. */
const measure = (line: Locator) =>
  line.evaluate((el) => {
    const part = (query: string) => el.querySelector(query)!.getBoundingClientRect()
    const row = el.getBoundingClientRect()
    const name = el.querySelector('.truncate')!
    const end = part('.request-line-end')
    const chevron = part('.disclosure-chevron')
    return {
      rowRight: row.right,
      nameRight: name.getBoundingClientRect().right,
      endRight: end.right,
      chevronRight: chevron.right,
      endVisible: end.width > 0,
      chevronVisible: chevron.width > 0,
      truncated: name.scrollWidth > name.clientWidth,
      contained: el.scrollWidth <= el.clientWidth,
    }
  })

test('long unbroken approval text stays inside its settled row', async () => {
  const { browser, page } = await attach()
  const viewport = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }))
  await page.setViewportSize({ width: 887, height: 825 })
  const script = test.info().outputPath('permission_path_agent.py')
  writeFileSync(script, readFileSync(agent, 'utf8')
    .replaceAll('"Edit a.txt"', JSON.stringify(longTitle))
    .replaceAll('"name":"Allow"', `"name":${JSON.stringify(longOutcome)}`))
  let botId: string | undefined
  try {
    const name = `Approval overflow e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(script), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'go' })

    const card = page.locator('.permission-card')
    await expect(card).toContainText('Add the folder')
    await card.locator('.approval-answer').first().click()

    const line = page.locator('.request-line').last()
    await expect(line).toContainText('Yes, trust')
    const box = await measure(line)
    expect(box.truncated).toBe(true)
    expect(box.endVisible).toBe(true)
    expect(box.chevronVisible).toBe(true)
    expect(box.nameRight).toBeLessThanOrEqual(box.rowRight + 0.5)
    expect(box.endRight).toBeLessThanOrEqual(box.rowRight + 0.5)
    expect(box.chevronRight).toBeLessThanOrEqual(box.rowRight + 0.5)
    expect(box.contained).toBe(true)

    // The row is still the control that opens what the request asked with.
    await line.click()
    await expect(line).toHaveAttribute('aria-expanded', 'true')
    await expect(page.locator('.request-detail')).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('permission-path-overflow.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.setViewportSize(viewport).catch(() => {})
    await browser.close()
  }
})
