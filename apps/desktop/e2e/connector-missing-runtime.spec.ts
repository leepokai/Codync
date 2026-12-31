import { test, expect } from '@playwright/test'
import { api, attach, openPage } from './sandbox.ts'

type Option = { id: string; kind: string; missing?: string | null }
const registryName = 'io.github.github/github-mcp-server'

// A way to run a connector whose runtime this computer hasn't got (GitHub's container without Docker) can't be added:
// the sheet opens on one that runs, the other reads Needs docker, and choosing it shows why instead of its inputs.
test('a way to run that needs a missing runtime says so and turns Connect off', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  try {
    const info = await api<{ options: Option[] }>(page, 'connectorInfo', { registryName })
    test.skip(!info.options.some((o) => o.kind === 'oci' && o.missing), 'docker is on this computer: connector-container-token covers that')
    expect(info.options[0].missing ?? null, 'runnable ways come first').toBeNull()
    await openPage(page, 'Marketplace')
    await page.getByRole('tab', { name: 'Connectors' }).click()
    const search = page.getByRole('textbox', { name: 'Search agents, connectors and skills' })
    await search.fill('github-mcp-server')
    await search.press('Enter')
    const row = page.locator('.market-row', { hasText: 'Connect AI assistants to GitHub - manage repos' }).first()
    await row.getByText('GitHub', { exact: true }).click()
    const sheet = page.locator('.modal-content', { has: page.locator('.connector-detail') })
    const add = sheet.getByRole('button', { name: 'Connect', exact: true })
    await add.click()
    await expect(sheet.getByText('Needs docker')).toBeVisible()
    await expect(sheet.getByText(/isn't installed on/)).toHaveCount(0)
    await sheet.getByText('(oci)').click()
    await expect(sheet.getByText(/^Runs with docker, which isn't installed on /)).toBeVisible()
    await expect(sheet.getByPlaceholder('token', { exact: true })).toHaveCount(0)
    await expect(add).toBeDisabled()
  } finally {
    await page.keyboard.press('Escape')
    await browser.close()
  }
})
