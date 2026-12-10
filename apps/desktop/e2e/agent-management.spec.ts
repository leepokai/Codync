import { test, expect } from '@playwright/test'
import { api, attach, openPage } from './sandbox.ts'

type Hello = { agentManagement?: boolean; backends: { id: string; name: string; enabled?: boolean; uninstallable?: boolean; available?: boolean }[] }

/** The agent's card in Extensions' Agents grid (its pin button rides beside the card, not inside it). */
function agentCard(page: import('@playwright/test').Page, name: string) {
  return page.locator('.agent-card-wrap', { hasText: name }).first()
}

test('an agent can be pinned, disabled and shown again, and an in-use one cannot be uninstalled', async () => {
  const { browser, page } = await attach()
  const name = `Agent mgmt e2e ${Date.now()}`
  let botId: string | undefined
  let target: { id: string; name: string; uninstallable?: boolean } | undefined
  try {
    const hello = await api<Hello>(page, 'hello', {})
    expect(hello.agentManagement, 'the sandbox host offers agent management').toBe(true)
    // The first agent the list offers that isn't behind a sign-in problem of its own; any will do.
    target = hello.backends.find((b) => b.available) ?? hello.backends[0]
    expect(target, hello.backends.map((b) => b.id).join(', ')).toBeTruthy()
    const agentName = target!.name

    // Uninstall is refused while a bot uses the agent, naming it (and never actually removes anything here).
    if (target!.uninstallable === true) {
      botId = (await api<{ bot: { id: string } }>(page, 'createBot', {
        name, backend: target!.id, connectors: [], skills: [], notify: false,
      })).bot.id
      let refusal = ''
      try {
        await api(page, 'uninstallAgent', { backend: target!.id })
      } catch (e) {
        refusal = String(e)
      }
      expect(refusal, 'uninstall while used must refuse').toContain('still used by')
      await page.reload()
    }

    await openPage(page, 'Extensions')
    const agentsTab = page.getByRole('tab', { name: 'Agents' })
    if (await agentsTab.isVisible().catch(() => false)) await agentsTab.click()
    const card = agentCard(page, agentName)
    await card.scrollIntoViewIfNeeded()
    await expect(card).toContainText(agentName)

    // Pinning puts the agent in its own group at the top of the list.
    await card.locator('.agent-card-pin button').click()
    await expect(page.locator('.market-section-title', { hasText: 'Pinned' })).toBeVisible()
    await expect(agentCard(page, agentName)).toBeVisible()

    // Open its sheet and turn it off: anyone still using it is named first, when there is anyone.
    await card.locator('.agent-card').click()
    const enabledSwitch = page.locator('button.switch', { hasText: 'Enabled' }).first()
    await expect(enabledSwitch).toBeVisible()
    await expect(enabledSwitch).toHaveAttribute('aria-checked', 'true')
    await enabledSwitch.click()
    const disable = page.getByRole('button', { name: 'Disable' })
    if (await disable.isVisible().catch(() => false)) await disable.click()

    const off = await api<Hello>(page, 'hello', {})
    expect(off.backends.find((b) => b.id === target!.id)?.enabled, 'the host holds the agent off').toBe(false)

    // The sheet closes; the agent is out of the list until disabled agents are shown.
    await page.getByRole('button', { name: 'Close' }).first().click()
    await expect(agentCard(page, agentName)).toHaveCount(0)
    await page.locator('button.switch', { hasText: 'Show disabled and not installed agents' }).click()
    await expect(agentCard(page, agentName)).toBeVisible()

    // Back on, through the sheet again, so the host is left as it was found.
    await agentCard(page, agentName).locator('.agent-card').click()
    const on = page.locator('button.switch', { hasText: 'Enabled' }).first()
    await expect(on).toHaveAttribute('aria-checked', 'false')
    await on.click()
    const back = await api<Hello>(page, 'hello', {})
    expect(back.backends.find((b) => b.id === target!.id)?.enabled).toBe(true)
  } finally {
    if (target) await api(page, 'setAgentEnabled', { backend: target.id, enabled: true }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
