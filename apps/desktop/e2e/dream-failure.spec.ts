import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, rosterRow, useEnglish } from './sandbox.ts'

// A scripted agent that answers a dream run with an error when run as `failing` (host/tests/fixtures/memory_agent.py).
const memoryAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/memory_agent.py')

useEnglish()

test('the Dreams tab shows a failed dream with its error, and nothing before one fails (#772)', async () => {
  const { browser, page } = await attach()
  const name = `Dream failure e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `${fixtureCommand(memoryAgent)} failing`, connectors: [], skills: [], notify: false,
    })).bot.id
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'Dreams', exact: true }).click()
    await expect(details.getByText('No dreams yet.')).toBeVisible()
    await expect(details.getByText('Dreaming failed')).toHaveCount(0)

    await api(page, 'send', { botId, text: 'Please always explain things to me concisely in Traditional Chinese.' })
    await expect.poll(async () => (await api<{ entries: { kind: string; data: { final?: boolean } }[] }>(page, 'history', { botId }))
      .entries.some((e) => e.kind === 'agent' && e.data.final === true), { timeout: 30_000 }).toBe(true)
    // A new session asks dreaming to run now.
    await api(page, 'newSession', { botId })
    await expect(details.getByText('Dreaming failed', { exact: false })).toBeVisible({ timeout: 30_000 })
    await expect(details.getByText('Tried 1 times in a row', { exact: false })).toBeVisible()
    await expect(details.getByText('rate limited', { exact: false })).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
