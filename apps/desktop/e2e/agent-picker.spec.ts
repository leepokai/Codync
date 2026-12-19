import { test, expect } from '@playwright/test'
import { agents, api, attach, dropLoginProfile, keyedLogin, openDetails, steerBot } from './sandbox.ts'

test("the bot's settings pick its agent and login in the model panel's rail, each login once", async () => {
  const { browser, page } = await attach()
  const name = `Agent picker e2e ${Date.now()}`
  let botId: string | undefined
  let login: string | undefined
  try {
    // Clients key their agent lists by id, so the host lists each agent once.
    const backends = await agents(page)
    const ids = backends.map((b) => b.id)
    expect(new Set(ids).size, ids.join(', ')).toBe(ids.length)
    expect(backends.filter((b) => b.name === 'Kiro CLI')).toHaveLength(1)
    login = await keyedLogin(page, 'kiro', 'E2E key')

    botId = (await steerBot(page, name, 1)).id
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    const field = page.locator('.details-panel .model-picker-field')
    await field.click()
    const rail = page.locator('.model-picker .model-picker-agent:not(.model-picker-add)')
    await expect(page.locator('.model-picker .model-picker-agent[aria-label^="Kiro CLI"]')).toBeVisible()
    const labels = await rail.evaluateAll((seats) => seats.map((s) => s.getAttribute('aria-label')))
    expect(new Set(labels).size, labels.join(', ')).toBe(labels.length)
    // Only agents with a login to run on: one nobody installed or signed in to has no seat, an API key gives it one.
    const listed = await agents(page)
    const out = listed.filter((b) => b.defaultLogin === false && !b.loginProfiles?.some((p) => p.signedIn))
    expect(out.length, 'the registry lists agents this computer has no login of').toBeGreaterThan(0)
    for (const b of out) expect(labels.filter((l) => l?.startsWith(`${b.name} (not installed)`) || l === b.name || l?.startsWith(`${b.name} · `)), b.id).toEqual([])
    expect(labels.filter((l) => l?.startsWith('Kiro CLI') && l.endsWith('E2E key'))).toHaveLength(1)
    await page.screenshot({ path: 'test-results/agent-picker-logins.png' })

    for (const agent of ['Custom command', 'Kiro CLI']) {
      await page.locator(`.model-picker .model-picker-agent[aria-label^="${agent}"]`).first().click()
      await expect(field).toContainText(agent)
      await expect(page.locator('.model-picker .bot-command')).toHaveCount(agent === 'Custom command' ? 1 : 0)
    }
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})

// A short window (a small laptop, or a window shrunk by hand) still holds the whole panel: its rail and list give up
// height instead of running off the window's edge, where the last agents could be neither seen nor clicked.
test('in a short window the model panel stays inside it, and its last agent can be picked', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Short picker e2e ${Date.now()}`
  let botId: string | undefined
  let login: string | undefined
  try {
    login = await keyedLogin(page, 'kiro', 'E2E key')
    botId = (await steerBot(page, name, 1)).id
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1024, height: 560, deviceScaleFactor: 1, mobile: false })
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    await page.locator('.details-panel .model-picker-field').click()
    const panel = page.locator('.model-picker')
    await expect(panel).toBeVisible()
    const [box, height] = [await panel.boundingBox(), await page.evaluate(() => innerHeight)]
    expect(box!.y).toBeGreaterThanOrEqual(0)
    expect(box!.y + box!.height).toBeLessThanOrEqual(height)
    // The bot runs the last seat (Custom command), so another one is picked first.
    await page.locator('.model-picker .model-picker-agent[aria-label^="Kiro CLI"]').first().click()
    const last = page.locator('.model-picker .model-picker-agent:not(.model-picker-add)').last()
    await expect(last).toHaveAttribute('aria-pressed', 'false')
    await last.click()
    await expect(last).toHaveAttribute('aria-pressed', 'true')
    await expect(page.locator('.details-panel .model-picker-field')).toContainText('Custom command')
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})
