import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails } from './sandbox.ts'

// A scripted agent whose `modes.json` is its `session/new` answer (host/tests/fixtures/team_agent.py).
const teamAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')

// pi's thinking levels (host/crates/agent/src/pi.rs), which pi-acp lists both as a `thought_level` option and as
// session modes (#1312).
const levels = ['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']
const piSession = {
  configOptions: [{
    type: 'select', id: 'thought_level', name: 'Thinking', category: 'thought_level', currentValue: 'medium',
    options: levels.map((l) => ({ value: l, name: `Thinking: ${l}` })),
  }],
  modes: { currentModeId: 'medium', availableModes: levels.map((l) => ({ id: l, name: `Thinking: ${l}` })) },
}

type Entry = { kind: string; data: { text?: string; final?: boolean } }

// The bot works in Bypass permissions, as one Pi takes over from Claude Code does: the scripted agent's session goes
// through the host's `Modes::from_session` and `switch` like Pi's. Before #1312 its thinking levels read as its modes,
// none could stand in for Bypass permissions, and the turn didn't start ("doesn't have bypassPermissions").
test('an agent that lists its thinking levels as modes, as pi-acp does, runs a bypass bot and offers Codync\'s own Permissions', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Pi thinking e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(teamAgent), connectors: [], skills: [], notify: false,
      mode: 'bypassPermissions',
    })
    botId = bot.id
    writeFileSync(join(bot.cwd, 'modes.json'), JSON.stringify(piSession))
    // The agent lists its modes when its session starts.
    await api(page, 'send', { botId, text: 'hi' })
    const replied = async () => (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries.some((e) => e.kind === 'agent' && e.data.final)
    await expect.poll(replied, { timeout: 40_000 }).toBe(true)
    const notices = (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries
      .filter((e) => e.kind === 'notice').map((e) => e.data.text ?? '')
    expect(notices.filter((t) => /doesn't have/.test(t))).toEqual([])

    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    // A mode the agent's list lacks shows as its id (agent-mode.ts `modeChoices`), last among the choices.
    await expect(page.locator('.details-panel .model-picker-field-mode')).toHaveText('bypassPermissions')
    await page.locator('.details-panel .model-picker-field').click()
    await page.locator('.model-picker .model-picker-permissions').click()
    const choices = page.getByRole('menuitemradio')
    await expect(choices).toHaveCount(3)
    await expect(choices.nth(0)).toContainText('Ask me')
    await expect(choices.nth(1)).toContainText('Approve automatically')
    await expect(choices.nth(2)).toContainText('bypassPermissions')
    await expect(page.getByRole('menuitemradio', { name: /Thinking/ })).toHaveCount(0)
    await page.keyboard.press('Escape')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
