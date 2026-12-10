import { test, expect } from '@playwright/test'
import { resolve } from 'node:path'
import { agents, attach, openLoginProfiles } from './sandbox.ts'

// Structural only: what the host's `agentMcp` answers depends on the CLIs and logins this computer has (Claude Code
// reads for about 9 s), so the spec checks the card, its login picker and its footer, never a server.
test('an agent that has MCP servers per login shows its MCP card, and its picker switches the login', async () => {
  const { browser, page } = await attach()
  try {
    const agent = (await agents(page)).find((b) => b.installed && b.agentMcp)
    test.skip(!agent, 'Needs Claude Code or Codex installed on this computer.')
    if (!agent) return
    const defaultLabel = agent.defaultLoginProfile?.name ?? 'Default login'
    const logins = await openLoginProfiles(page, agent)
    const card = logins.locator('section.card-section', { hasText: 'MCP servers' })
    await expect(card).toBeVisible({ timeout: 30_000 })
    // Read-only card: the footer's Refresh (or the failure line's) shows once the first read is over.
    await expect(card.getByRole('button', { name: 'Refresh' })).toBeVisible({ timeout: 90_000 })
    // The picker lists the default login first, then the agent's login profiles.
    await card.locator('.choice-picker').click()
    await expect(page.getByRole('menuitemradio', { name: defaultLabel })).toBeVisible()
    await page.getByRole('menuitemradio', { name: defaultLabel }).click()
    await expect(card.locator('.choice-picker')).toContainText(defaultLabel)
    // The old Connectors row is replaced by the card for this agent.
    await expect(logins.locator('.agent-brings-row', { hasText: 'Connectors' })).toHaveCount(0)
    await card.getByRole('button', { name: 'Refresh' }).click()
    await expect(card).toBeVisible()
  } finally {
    await page.reload() // Leaves Extensions, which would cover what the next spec clicks.
    await browser.close()
  }
})

const fixturePath = resolve(__dirname, 'login-profile-mcp-fixture.tsx').replace(/\\/g, '/')
const fixture = fixturePath.startsWith('/') ? `/@fs${fixturePath}` : `/@fs/${fixturePath}`

test('offline, picking another login shows its own kept servers, never the last login\'s servers or failure', async () => {
  const { browser, page } = await attach()
  try {
    await page.evaluate(async (path) => {
      const { mount } = (await import(path)) as typeof import('./login-profile-mcp-fixture.tsx')
      ;(window as unknown as { __agentMcp: ReturnType<typeof mount> }).__agentMcp = mount()
    }, fixture)
    const card = page.locator('.e2e-agent-mcp section.card-section', { hasText: 'MCP servers' })
    const rows = card.locator('.mcp-row')
    const failure = card.getByText("Couldn't load this login's connectors.")
    const pick = async (name: string) => {
      await card.locator('.choice-picker').click()
      await page.getByRole('menuitemradio', { name }).click()
      await expect(page.getByRole('menu')).toHaveCount(0)
    }
    await expect(rows).toContainText(['default-server'])
    await pick('Broken')
    await expect(failure).toBeVisible()
    await page.evaluate(() => (window as unknown as { __agentMcp: { goOffline: () => void } }).__agentMcp.goOffline())
    await pick('Work')
    await expect(rows).toContainText(['work-server'])
    await expect(failure).toHaveCount(0)
    await pick('Default login')
    await expect(rows).toContainText(['default-server'])
    await pick('Broken')
    await expect(rows).toHaveCount(0)
    await expect(failure).toHaveCount(0)
  } finally {
    await page.reload() // Drops the overlay.
    await browser.close()
  }
})
