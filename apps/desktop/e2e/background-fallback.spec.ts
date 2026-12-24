import { test, expect, type Page } from '@playwright/test'
import { randomUUID } from 'node:crypto'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { agent } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, rosterRow, typeMessage, useEnglish } from './sandbox.ts'

// What a bot does beside its chat goes down its fallback list as the chat does: its dreaming, a side question, its name
// and a call's title.
const memoryAgent = resolve(__dirname, '../../../host/tests/fixtures/memory_agent.py')

type Bot = { id: string; sideUnavailable?: string | null }

useEnglish()

/** Runs `check` on the open chat of a Kimi Code bot (relay_agent.py) that is out of usage since its answer to the last of
 * its `messages`, with Codex behind it: memory_agent.py, or an agent that answers everything with `says`. Without a
 * `name` the bot is to get one. Kimi's files are in a temporary folder, the one place a side question's sandbox lets it
 * write. */
async function onLimitedBot(
  name: string, check: (page: Page, bot: Bot) => Promise<void>, { messages = 1, says }: { messages?: number; says?: string } = {},
) {
  const { browser, page } = await attach()
  const folder = mkdtempSync(join(tmpdir(), 'background-fallback-'))
  const next = says === undefined ? fixtureCommand(memoryAgent) : agent(`"${join(folder, 'next')}"`)
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: 'kimi', command: agent(`"${join(folder, 'own')}"`), connectors: [], skills: [], notify: false,
      fallbacks: [{ backend: 'codex', command: next, model: null, modelOptions: {} }],
    })
    botId = bot.id
    writeFileSync(join(folder, 'own.says'), 'Noted.')
    if (says !== undefined) writeFileSync(join(folder, 'next.says'), says)
    await rosterRow(page, name || 'New Bot').click()
    for (let sent = 1; sent <= messages; sent++) {
      if (sent === messages) writeFileSync(join(folder, 'own.last'), '')
      await typeMessage(page, 'Please always explain things to me concisely in Traditional Chinese.')
      await expect(page.locator('.transcript').getByText('Noted.', { exact: true })).toHaveCount(sent, { timeout: 30_000 })
    }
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

test('a bot gets its name from the next agent when its own is out of usage', async () => {
  const name = `Build Watcher ${Date.now()}`
  // The host names a bot after its third answer.
  await onLimitedBot('', async (page) => {
    await expect(rosterRow(page, name)).toBeVisible({ timeout: 30_000 })
  }, { messages: 3, says: `name: ${name}` })
})

test('a call gets its title from the next agent when the bot\'s own is out of usage', async () => {
  await onLimitedBot(`Title fallback e2e ${Date.now()}`, async (page, bot) => {
    const callId = randomUUID()
    await api(page, 'startCall', { botId: bot.id, callId, mode: 'device' })
    const line = { from: 'user', text: 'Is the build green?', at: Date.now(), id: randomUUID() }
    await api(page, 'endCall', { botId: bot.id, callId, seconds: 5, lines: [line] })
    await expect(page.locator('.call-line-row')).toContainText('Build status', { timeout: 30_000 })
  }, { says: 'title: Build status' })
})
