import { test, expect } from '@playwright/test'
import { api, attach, openPage } from './sandbox.ts'

type Connector = { id: string; name: string; kind: string; command: string | null; keys: string[]; registryName: string | null }
const registryName = 'io.github.github/github-mcp-server'

// Issue #711: the registry's GitHub 2.3.0 container package sets `-e GITHUB_PERSONAL_ACCESS_TOKEN={token}`.
// Its token is an install field now, and it reaches the container as env, never on the command line.
test('the GitHub container connector asks for its token and keeps it as env', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const ours = async () => (await api<{ items: Connector[] }>(page, 'connectors', {})).items.filter((c) => c.registryName === registryName || c.name === 'GitHub')
  try {
    const info = await api<{ options: { kind: string; missing?: string | null }[] }>(page, 'connectorInfo', { registryName })
    test.skip(info.options.some((o) => o.kind === 'oci' && o.missing), "docker isn't on this computer: connector-missing-runtime covers that")
    for (const c of await ours()) await api(page, 'removeConnector', { id: c.id })
    await page.reload()
    await openPage(page, 'Extensions')
    await page.getByRole('tab', { name: 'Connectors' }).click()
    const search = page.getByRole('textbox', { name: 'Search agents, connectors and skills' })
    await search.fill('github-mcp-server')
    await search.press('Enter')
    const row = page.locator('.market-row', { hasText: 'Connect AI assistants to GitHub - manage repos' }).first()
    await row.getByText('GitHub', { exact: true }).click()
    const sheet = page.locator('.modal-content', { has: page.locator('.connector-detail') })
    await sheet.getByRole('button', { name: 'Connect', exact: true }).click()
    await sheet.getByText('(oci)').click()
    const token = sheet.getByPlaceholder('token', { exact: true })
    await expect(token).toBeVisible()
    await token.fill('e2e-issue-711-token')
    await sheet.getByRole('button', { name: 'Connect', exact: true }).click()
    await expect.poll(async () => (await ours()).length, { timeout: 60_000 }).toBe(1)
    // The token is kept as the container's env (its name only on the command line, checked in install.rs's tests).
    const [c] = await ours()
    expect(c).toMatchObject({ kind: 'local', command: 'docker', keys: ['GITHUB_PERSONAL_ACCESS_TOKEN'] })
    expect(JSON.stringify(c)).not.toContain('e2e-issue-711-token')
  } finally {
    await page.keyboard.press('Escape')
    for (const c of await ours().catch(() => [])) await api(page, 'removeConnector', { id: c.id }).catch(() => {})
    await page.reload()
    await browser.close()
  }
})
