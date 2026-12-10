import { test, expect } from '@playwright/test'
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
