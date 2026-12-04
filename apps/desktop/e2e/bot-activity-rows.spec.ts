import { test, expect, type Page } from '@playwright/test'
import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, d1, echoBot, openDetails, openPage, sandbox } from './sandbox.ts'

type View = { networks: { id: string; name: string }[]; assistants?: boolean }

const USER = 'user_e2e_activity'

const row = (page: Page, name: string) => page.locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })

test("bot settings' Activity shows the network and cloud assistant switches as rows of their own", async () => {
  test.skip(!existsSync(join(sandbox().home, 'cloud/local-cloud.json')), "Needs the sandbox's own local cloud (npm run dev -- --cdp --local-cloud).")
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const before = await api<View>(page, 'networkView', {})
  let made: string | undefined
  let botId: string | undefined
  try {
    // Direct only: the network stays on this computer, with no relay to reach.
    const network = `e2e-${Date.now()}`
    await api(page, 'networkCreate', { network, connector: 'private' })
    made = (await api<View>(page, 'networkView', {})).networks.find((n) => n.name === network)?.id
    // Cloud assistants need the computer in an account: the sandbox's computer joins one, and a new connection pulls it.
    const [computer] = d1('SELECT id FROM computers LIMIT 1') as { id: string }[]
    d1(`INSERT OR IGNORE INTO accounts(user_id, email, created_at) VALUES ('${USER}', NULL, ${Date.now()});
      UPDATE computers SET owner_user_id = '${USER}', claimed_at = ${Date.now()} WHERE id = '${computer!.id}'`)
    await api(page, 'setCloud', { enabled: false })
    await api(page, 'setCloud', { enabled: true })
    await expect.poll(() => api(page, 'setAssistants', { enabled: true }).then(() => true, () => false), { timeout: 30_000 }).toBe(true)

    const name = `Activity e2e ${Date.now()}`
    botId = (await echoBot(page, name)).id
    await openPage(page, 'Bots')
    await row(page, name).click()
    const details = await openDetails(page, 'Settings')
    const activity = details.locator('section.card-section', { has: page.getByRole('heading', { name: 'Activity', exact: true }) })
    const offered = activity.locator('.card-row', { hasText: 'Offered to the network' })
    const reachable = activity.locator('.card-row', { hasText: 'Reachable by cloud assistants' })
    await expect(offered).toHaveCount(1)
    await expect(reachable).toHaveCount(1)
    // One switch per row: the two were once squeezed side by side into a single row.
    await expect(offered.getByText('Reachable by cloud assistants')).toHaveCount(0)
    await expect(offered.getByRole('switch')).toHaveCount(1)
    await activity.screenshot({ path: test.info().outputPath('activity.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (made) await api(page, 'networkLeave', { network: made }).catch(() => {})
    await api(page, 'setAssistants', { enabled: before.assistants ?? false }).catch(() => {})
    await browser.close()
  }
})
