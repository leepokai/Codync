import { test, expect, type Page } from '@playwright/test'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, rosterRow, typeMessage, useEnglish } from './sandbox.ts'

// What a bot does beside its chat goes down its fallback list as the chat does: its dreaming and a side question.
const fixtures = resolve(__dirname, '../../../host/tests/fixtures')

useEnglish()

/** Runs `check` on the open chat of a Kimi Code bot that ran out of usage since its first answer (relay_agent.py) and
 * has Codex behind it (memory_agent.py). Kimi's files are in a temporary folder, the one place a side question's sandbox
 * lets it write. */
async function onLimitedBot(name: string, check: (page: Page, bot: { id: string; sideUnavailable?: string | null }) => Promise<void>) {
  const { browser, page } = await attach()
  const folder = mkdtempSync(join(tmpdir(), 'background-fallback-'))
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; sideUnavailable?: string | null } }>(page, 'createBot', {
      name, backend: 'kimi', command: `${fixtureCommand(join(fixtures, 'relay_agent.py'))} "${join(folder, 'own')}"`, connectors: [], skills: [], notify: false,
      fallbacks: [{ backend: 'codex', command: fixtureCommand(join(fixtures, 'memory_agent.py')), model: null, modelOptions: {} }],
    })
    botId = bot.id
    writeFileSync(join(folder, 'own.says'), 'Noted.')
    await rosterRow(page, name).click()
    await typeMessage(page, 'Please always explain things to me concisely in Traditional Chinese.')
    await expect(page.locator('.transcript').getByText('Noted.', { exact: true })).toBeVisible({ timeout: 30_000 })
    writeFileSync(join(folder, 'own.limit'), '')
    await check(page, bot)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(folder, { recursive: true, force: true })
    await browser.close()
  }
}

test('dreaming goes on with the next agent when the bot\'s own is out of usage', async () => {
  await onLimitedBot(`Dream fallback e2e ${Date.now()}`, async (page, bot) => {
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'Dreams', exact: true }).click()
    await expect(details.getByText('No dreams yet.')).toBeVisible()
    // A new session asks dreaming to run now.
    await api(page, 'newSession', { botId: bot.id })
    await expect(details.getByText('+ Prefers concise Traditional Chinese explanations')).toBeVisible({ timeout: 30_000 })
    await expect(details.getByText('Dreaming failed', { exact: false })).toHaveCount(0)
  })
})

test('a side question goes on with the next agent, and a line above the answer says which', async () => {
  await onLimitedBot(`Side fallback e2e ${Date.now()}`, async (page, bot) => {
    test.skip(Boolean(bot.sideUnavailable), bot.sideUnavailable ?? '')
    await typeMessage(page, '/side What did I ask you?')
    const notices = page.locator('.transcript .chat-notice')
    await expect(notices).toHaveText([
      /^Kimi Code reached its usage limit \(.+\)\. Codex answered this side question\.$/,
      'I will keep my explanations short.',
    ], { timeout: 30_000 })
  })
})
