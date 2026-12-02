import { test, expect, type Page } from '@playwright/test'
import { api, appPage, attach, openPage } from './sandbox.ts'

type Skill = { source: string; installedId: string; name: string }
type Connector = { id: string; registryName: string | null }
const githubConnector = 'io.github.github/github-mcp-server'

async function removeFromInstalled(page: Page, name: string) {
  await appPage(page).locator('.market-installed').click()
  const remove = page.locator('.market-remove').and(page.getByLabel(`Remove ${name}`, { exact: true }))
  await remove.click()
  await page.getByRole('button', { name: 'Remove', exact: true }).click()
  await expect(remove).toBeHidden()
  await page.locator('.market-screen-header').getByRole('button', { name: 'Back' }).click()
}

// A catalog row reads Added from what's installed now, so removing it from Installed shows Add again without reopening Extensions.
test('a catalog skill removed from Installed shows Add again at once', async () => {
  test.setTimeout(120_000) // Adding a catalog skill downloads it from GitHub.
  const { browser, page } = await attach()
  const installedIds = async () => (await api<{ items: { id: string }[] }>(page, 'skills', {})).items.map((s) => s.id)
  let skill: Skill | undefined
  try {
    const before = await installedIds()
    skill = (await api<{ items: Skill[] }>(page, 'marketSkills', {})).items.find((s) => !before.includes(s.installedId))
    expect(skill, 'a catalog skill that is not installed').toBeDefined()
    const { name } = skill!
    await openPage(page, 'Extensions')
    await page.getByRole('tab', { name: 'Skills' }).click()
    const row = appPage(page).locator('.market-row', { has: page.getByText(name, { exact: true }) })
    await row.locator('.capsule-action', { hasText: 'Add' }).click()
    await expect(row.locator('.market-row-added')).toBeVisible({ timeout: 60_000 })

    await removeFromInstalled(page, name)
    await expect(row.locator('.market-row-added')).toBeHidden()
    await expect(row.locator('.capsule-action', { hasText: 'Add' })).toBeVisible()
  } finally {
    if (skill) {
      const id = skill.installedId
      if ((await installedIds().catch((): string[] => [])).includes(id)) await api(page, 'removeSkill', { id }).catch(() => {})
    }
    await page.reload().catch(() => {}) // Leaves Extensions, which would cover what the next spec clicks.
    await browser.close()
  }
})

// The reported case: GitHub removed from Installed kept its checkmark in Connectors until Extensions was reopened.
test('a catalog connector removed from Installed shows Add again at once', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const ours = async () => (await api<{ items: Connector[] }>(page, 'connectors', {})).items.filter((c) => c.registryName === githubConnector)
  try {
    for (const c of await ours()) await api(page, 'removeConnector', { id: c.id })
    await page.reload()
    await openPage(page, 'Extensions')
    await page.getByRole('tab', { name: 'Connectors' }).click()
    const search = page.getByRole('textbox', { name: 'Search agents, connectors and skills' })
    await search.fill('github-mcp-server')
    await search.press('Enter')
    const row = appPage(page).locator('.market-row', { hasText: 'Connect AI assistants to GitHub - manage repos' }).first()
    await row.getByText('GitHub', { exact: true }).click()
    const sheet = page.locator('.modal-content', { has: page.locator('.connector-detail') })
    await sheet.getByRole('button', { name: 'Connect', exact: true }).click()
    // The container needs Docker: without it that choice can't be added (connector-missing-runtime), so the sheet's
    // first choice, Hosted, is, with a token so it signs in nowhere.
    const info = await api<{ options: { kind: string; missing?: string | null }[] }>(page, 'connectorInfo', { registryName: githubConnector })
    if (info.options.some((o) => o.kind === 'oci' && o.missing)) {
      await sheet.getByPlaceholder('Authorization', { exact: true }).fill('Bearer e2e-catalog-added-token')
    } else {
      await sheet.getByText('(oci)').click()
      await sheet.getByPlaceholder('token', { exact: true }).fill('e2e-catalog-added-token')
    }
    await sheet.getByRole('button', { name: 'Connect', exact: true }).click()
    await expect(row.locator('.market-row-added')).toBeVisible({ timeout: 60_000 })
    // Its first start may fail without a token, and the sheet stays open to say so; the connector is installed either way.
    await page.keyboard.press('Escape')
    await expect(sheet).toBeHidden()

    await removeFromInstalled(page, 'GitHub')
    await expect(row.locator('.market-row-added')).toBeHidden()
    await expect(row.locator('.capsule-action', { hasText: 'Add' })).toBeVisible()
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    for (const c of await ours().catch((): Connector[] => [])) await api(page, 'removeConnector', { id: c.id }).catch(() => {})
    await page.reload().catch(() => {})
    await browser.close()
  }
})
