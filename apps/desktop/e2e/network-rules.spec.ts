import { test, expect } from '@playwright/test'
import { api, appPage, attach, openPage } from './sandbox.ts'

type Rule = { fromComputer: string; fromAgent: string; toAgent: string; access: string }
type View = { networks: { id: string; name: string; rules: Rule[]; defaultAccess?: string }[] }

// Each level with the line under it, the most trusted first (docs/features/codync-network.md, Ceilings).
const LEVELS: [string, string][] = [
  ['Allow', 'Its requests run as the bot is set.'],
  ['Auto', 'The bot does by itself only what its agent judges safe, and asks you about the rest.'],
  ['Ask', 'Every change and command the bot makes for it waits for your approval.'],
  ['Deny', 'Its messages are refused.'],
]

test('a network rule takes one of four levels, and an Ask rule reads as one', async () => {
  const { browser, page } = await attach()
  let made: string | undefined
  try {
    const before = await api<View>(page, 'networkView', {})
    test.skip(before.networks.length > 0, 'The sandbox is already in a network: the rules card would not be the only one.')
    // Direct only: the network stays on this computer, with no relay to reach.
    const name = `e2e-${Date.now()}`
    await api(page, 'networkCreate', { network: name, connector: 'private' })
    const created = (await api<View>(page, 'networkView', {})).networks.find((n) => n.name === name)
    made = created?.id
    expect(made).toBeTruthy()
    // A computer no rule matches gets Auto, and the last row of the rules says so.
    expect(created?.defaultAccess).toBe('auto')

    await openPage(page, 'Network')
    const dialog = appPage(page)
    // Network is out of beta: its header carries no Beta pill.
    await expect(dialog.locator('.settings-section-header h3', { hasText: /^Network$/ })).toBeVisible()
    await expect(dialog.locator('.beta-tag')).toHaveCount(0)
    const fallback = dialog.locator('.settings-row', { hasText: 'Any computer → any bot' })
    await expect(fallback).toContainText('Default')
    await fallback.locator('.choice-picker').click()
    await page.getByRole('menuitemradio', { name: 'Ask for every request' }).click()
    const defaultAccess = async () => (await api<View>(page, 'networkView', {})).networks.find((n) => n.id === made)?.defaultAccess
    await expect.poll(defaultAccess).toBe('ask')
    await fallback.getByRole('button', { name: 'Restore default' }).click()
    await expect.poll(defaultAccess).toBe('auto')
    // The network's own card: the access rules' cards above it have an Add rule of their own.
    await dialog.locator('section', { hasText: 'Who may message bots here' }).getByRole('button', { name: 'Add rule' }).click()
    const sheet = page.locator('.network-sheet')
    const rows = sheet.locator('.choice-row')
    await expect(rows).toHaveCount(LEVELS.length)
    for (const [i, [label, detail]] of LEVELS.entries()) await expect(rows.nth(i)).toHaveText(label + detail)
    // A new rule starts at Deny.
    await expect(rows.nth(3).locator('.check-slot')).toHaveClass(/\bon\b/)

    await rows.nth(2).click()
    await expect(rows.nth(2).locator('.check-slot')).toHaveClass(/\bon\b/)
    await sheet.getByRole('button', { name: 'Add rule' }).click()
    await expect(sheet).toHaveCount(0)
    await expect(dialog.getByText('Ask: any bot on any computer → any bot here', { exact: true })).toBeVisible()
    const saved = (await api<View>(page, 'networkView', {})).networks.find((n) => n.id === made)?.rules
    expect(saved).toEqual([{ fromComputer: '*', fromAgent: '*', toAgent: '*', access: 'ask' }])
    // A rule for a computer that isn't in the network says so under it, and the others say nothing.
    const gone = { fromComputer: 'laptop', fromAgent: '*', toAgent: '*', access: 'allow' }
    await api(page, 'setNetworkRules', { network: made, rules: [gone, ...saved!] })
    const row = dialog.locator('.settings-row', { hasText: 'Allow: any bot on laptop → any bot here' })
    await expect(row).toContainText("No effect: laptop isn't in this network.")
    await expect(dialog.getByText('No effect:')).toHaveCount(1)
  } finally {
    if (made) await api(page, 'networkLeave', { network: made }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
