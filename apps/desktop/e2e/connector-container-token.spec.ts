import { test, expect } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { api, attach, openPage } from './sandbox.ts'

type Connector = { id: string; name: string; kind: string; command: string | null; keys: string[]; registryName: string | null }
const registryName = 'io.github.github/github-mcp-server'

/** The ids of GitHub's containers running on this computer: the check after Connect starts one in the background. */
function containers() {
  try {
    return execFileSync('docker', ['ps', '--format', '{{.ID}} {{.Image}}']).toString().split('\n')
      .filter((line) => line.includes('github-mcp-server')).map((line) => line.split(' ')[0])
  } catch {
    return [] // Docker's daemon isn't running: no container can be.
  }
}

// Issue #711: the registry's GitHub 2.3.0 container package sets `-e GITHUB_PERSONAL_ACCESS_TOKEN={token}`.
// Its token is an install field now, and it reaches the container as env, never on the command line.
test('the GitHub container connector asks for its token and keeps it as env', async () => {
  // The host's check after Connect may take its whole 90 s to pull and start the container.
  test.setTimeout(180_000)
  const { browser, page } = await attach()
  // Those running before Connect are someone else's (another sandbox, the user's own Codync): not waited for.
  let before: string[] | undefined
  const ours = async () => (await api<{ items: Connector[] }>(page, 'connectors', {})).items.filter((c) => c.registryName === registryName || c.name === 'GitHub')
  try {
    const info = await api<{ options: { kind: string; missing?: string | null }[] }>(page, 'connectorInfo', { registryName })
    test.skip(info.options.some((o) => o.kind === 'oci' && o.missing), "docker isn't on this computer: connector-missing-runtime covers that")
    for (const c of await ours()) await api(page, 'removeConnector', { id: c.id })
    await page.reload()
    await openPage(page, 'Marketplace')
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
    before = containers()
    await sheet.getByRole('button', { name: 'Connect', exact: true }).click()
    await expect.poll(async () => (await ours()).length, { timeout: 60_000 }).toBe(1)
    // The check that starts the container ends here, not inside the next spec (see the finally).
    await expect(sheet.getByText('Connecting…', { exact: true })).toHaveCount(0, { timeout: 100_000 })
    // The token is kept as the container's env (its name only on the command line, checked in install.rs's tests).
    const [c] = await ours()
    expect(c).toMatchObject({ kind: 'local', command: 'docker', keys: ['GITHUB_PERSONAL_ACCESS_TOKEN'] })
    expect(JSON.stringify(c)).not.toContain('e2e-issue-711-token')
  } finally {
    await page.keyboard.press('Escape')
    for (const c of await ours().catch(() => [])) await api(page, 'removeConnector', { id: c.id }).catch(() => {})
    // A container starting or stopping changes the network interfaces, which blanks a page loading then
    // (`net::ERR_NETWORK_CHANGED`): it ends here, before this reload and the next spec's.
    if (before) await expect.poll(() => containers().filter((id) => !before!.includes(id)), { timeout: 30_000 }).toEqual([])
    await page.reload()
    await browser.close()
  }
})
