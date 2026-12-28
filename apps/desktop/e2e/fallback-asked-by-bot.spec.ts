import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agent } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, jsonLines, typeMessage } from './sandbox.ts'

// Scripted agents (host/tests/fixtures/team_agent.py): the lead asks another bot, whose own agent has used up its limit
// (relay_agent.py), so its chat is on its fallback. With `--fork` that fallback can copy a session.
const teamAgent = fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/team_agent.py'))
const SAID = 'the parser is half done'

for (const { can, flags } of [{ can: 'can', flags: '--report --fork' }, { can: "can't", flags: '--report' }]) {
  test(`a bot on a fallback that ${can} fork answers another bot knowing its chat`, async () => {
    const { browser, page } = await attach()
    const stamp = Date.now()
    const bots: string[] = []
    const make = async (name: string, extra: object) => {
      const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
        name: `${name} ${stamp}`, backend: 'custom', connectors: [], skills: [], notify: false, ...extra,
      })
      bots.push(bot.id)
      return bot
    }
    try {
      await make('Asking', { command: teamAgent })
      const asked = await make('Asked', {
        command: agent('primary'), fallbacks: [{ backend: 'codex', command: `${teamAgent} ${flags}`, model: null, modelOptions: {} }],
      })
      writeFileSync(join(asked.cwd, 'primary.limit'), '')
      const transcript = page.locator('.transcript')
      await page.locator('.roster-row', { hasText: `Asked ${stamp}` }).click()
      await typeMessage(page, SAID)
      await expect(page.getByRole('button', { name: /^Using Codex: Custom agent reached its usage limit/ })).toBeVisible({ timeout: 30_000 })
      await expect(transcript.getByText(/^reply: /)).toBeVisible({ timeout: 30_000 })

      await page.locator('.roster-row', { hasText: `Asking ${stamp}` }).click()
      await typeMessage(page, `DELEGATE_REPORT ${asked.id}`)
      await expect(transcript.getByText('Relayed: Answer for the requesting bot')).toBeVisible({ timeout: 30_000 })

      const forks = jsonLines(join(asked.cwd, 'sessions.jsonl')).filter((r) => r.method === 'session/fork')
      // The question's own prompt: the conversation's conclusion may have reached the bot's chat after it.
      const heard = jsonLines<string>(join(asked.cwd, 'prompts.jsonl')).find((p) => p.includes('<group_chat ')) ?? ''
      expect(heard).toContain('REPORT')
      const handed = heard.includes('This is your own chat so far') && heard.includes(SAID)
      // A copy of the session holds the chat already; without one the chat goes ahead of the question.
      expect({ forks: forks.length, handed }).toEqual(can === 'can' ? { forks: 1, handed: false } : { forks: 0, handed: true })
    } finally {
      for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
      await browser.close()
    }
  })
}
