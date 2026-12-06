import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, typeMessage } from './sandbox.ts'

// Lists `review` and `compact` right after session/new, answers every prompt with `ok` (host/tests/fixtures/commands_agent.py).
// Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/commands_agent.py')

test('the / list shows the agent\'s own commands, and one goes to the agent as typed', async () => {
  const { browser, page } = await attach()
  const name = `Agent commands ${Date.now()}`
  const field = page.locator('.composer .composer-input')
  const rows = page.getByRole('listbox', { name: 'Commands' }).getByRole('option')
  let botId: string | undefined
  const { skill } = await api<{ skill: { id: string } }>(page, 'installSkill', { name: `Own skill ${Date.now()}`, description: 'A Codync skill', instructions: 'Say hi.' })
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [skill.id], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    // The agent lists its commands once it has started for the bot.
    await typeMessage(page, 'hello')
    await expect(page.locator('.transcript')).toContainText('ok')

    await field.fill('/')
    await expect(rows.filter({ hasText: 'review' })).toContainText('Review the changes')
    await expect(rows.filter({ hasText: 'compact' })).toContainText('Summarize the conversation')
    // Headings set Codync's own commands apart from the agent's.
    const headings = page.locator('.composer-menu .menu-section')
    await expect(headings).toHaveText(['Codync', /\S/])
    await expect(headings.last()).not.toHaveText('Codync')
    await field.fill('/compact')
    await expect(headings).toHaveCount(1, { timeout: 1000 })
    await expect(headings).not.toHaveText('Codync')
    await field.fill('/rev')
    await expect(rows).toHaveCount(1)
    // Every row and capsule carries its source's mark: the agent's own command shows its logo, `terminal` for an agent without one.
    await expect(rows.first().locator('.menu-icon [data-symbol="terminal"]')).toHaveCount(1)
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', '/review ')
    await expect(field.locator('.command-capsule[data-command="review"][data-icon="agent:custom"]')).toHaveCount(1)

    await field.pressSequentially('the last commit')
    await field.press('Enter')
    await expect.poll(async () => {
      const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
      return entries.filter((e) => e.kind === 'user').map((e) => e.data.text)
    }).toEqual(['hello', '/review the last commit'])
    const sent = page.locator('.bubble.user').last()
    await expect(sent.locator('.command-capsule[data-command="review"][data-icon="agent:custom"]')).toHaveCount(1)
    await sent.screenshot({ path: 'test-results/agent-command-bubble.png' })
    // Later in the text a command does nothing, so it stays text.
    await field.fill('look at /review again')
    await expect(field.locator('.command-capsule')).toHaveCount(0)
    await field.fill('')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await api(page, 'removeSkill', { id: skill.id }).catch(() => {})
    await browser.close()
  }
})

test('later in the text the / list offers the agent\'s own skills, which show as capsules', async () => {
  const { browser, page } = await attach()
  const name = `Agent skills ${Date.now()}`
  const field = page.locator('.composer .composer-input')
  const rows = page.getByRole('listbox', { name: 'Commands' }).getByRole('option')
  let botId: string | undefined
  try {
    // Started with `skills`, the agent keeps `tidy` in .agents/skills/tidy/SKILL.md and lists it with its commands.
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `${fixtureCommand(agent)} skills`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'hello')
    await expect(page.locator('.transcript')).toContainText('ok')

    await field.fill('fix this ')
    await field.pressSequentially('/')
    await expect(rows).toHaveCount(1)
    await expect(rows.first()).toContainText('Tidy up the text')
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', 'fix this /tidy ')
    await expect(field.locator('.command-capsule[data-command="tidy"][data-icon="agent:custom"]')).toHaveCount(1)
    await field.pressSequentially('please')
    await field.press('Enter')
    await expect.poll(async () => {
      const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
      return entries.filter((e) => e.kind === 'user').map((e) => e.data.text)
    }).toEqual(['hello', 'fix this /tidy please'])

    // Typed in full at the start, the agent's skill is a chip too: one Backspace takes it whole, and it goes as typed.
    const chip = field.locator('.command-capsule[data-command="tidy"]')
    await field.pressSequentially('/tidy')
    await expect(chip).toHaveCount(1)
    await field.press('Escape')
    await field.press('Backspace')
    await expect(field).toHaveAttribute('data-value', '')
    // Picked from the / list at the start, it's a chip as well.
    await field.fill('/tid')
    await rows.filter({ hasText: 'Tidy up the text' }).click()
    await expect(field).toHaveAttribute('data-value', '/tidy ')
    await expect(chip).toHaveCount(1)
    await field.fill('/tidy please')
    await expect(chip).toHaveCount(1)
    await field.press('End')
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', '')
    const bubble = page.locator('.bubble.user').last()
    await expect(bubble.locator('.command-capsule[data-command="tidy"]')).toHaveCount(1)
    await expect(bubble).toContainText('please')
    await bubble.screenshot({ path: 'test-results/agent-skill-leading-bubble.png' })
    await expect.poll(async () => {
      const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
      return entries.filter((e) => e.kind === 'user').map((e) => e.data.text).at(-1)
    }).toBe('/tidy please')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
