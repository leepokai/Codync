import { test, expect } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agents, api, attach, NO_STAND_INS, typeMessage, useEnglish } from './sandbox.ts'

// A side question works as its bot's chat does: in Turbo (Antigravity's launch flag) nothing is asked, in Default what
// the agent wants to run is asked on a card. The stand-in agy (host/tests/fixtures/turbo_agent.py) leads the sandbox
// host's search path only while this spec runs.
const root = resolve(__dirname, '../../..')
const standIn = join(root, 'host/tests/fixtures/bin/agy')

useEnglish()

test('a side question of a bot in Turbo asks nothing; in Default it asks on a card, and Allow has it answered', async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Turbo side e2e ${Date.now()}`
  let botId: string | undefined
  try {
    writeFileSync(standIn, `#!/bin/sh\nexec python3 -X utf8 -u '${join(root, 'host/tests/fixtures/turbo_agent.py')}' "$@"\n`)
    chmodSync(standIn, 0o755)
    // Never an Antigravity this computer has.
    await expect.poll(async () => (await agents(page)).find((a) => a.id === 'antigravity')?.path).toBe(standIn)
    const { bot } = await api<{ bot: { id: string; sideUnavailable?: string | null } }>(page, 'createBot', { name, backend: 'antigravity', connectors: [], skills: [], notify: false })
    botId = bot.id
    test.skip(Boolean(bot.sideUnavailable), bot.sideUnavailable ?? '')
    await page.locator('.roster-row', { hasText: name }).click()
    const answer = (text: string) => page.locator('.transcript .chat-notice', { hasText: text })
    const cards = page.locator('.transcript .permission-card')

    await api(page, 'updateBot', { id: botId, mode: 'bypassPermissions' })
    await typeMessage(page, '/side what is done?')
    await expect(answer('turbo: True, asked: never')).toBeVisible({ timeout: 30_000 })
    await expect(cards).toHaveCount(0)

    await api(page, 'updateBot', { id: botId, mode: 'default' })
    await typeMessage(page, '/side what is done?')
    const card = cards.filter({ hasText: 'Run a command' })
    await expect(card).toBeVisible({ timeout: 30_000 })
    await card.locator('.approval-answer', { hasText: /^\d*Allow$/ }).click()
    await expect(answer('turbo: False, asked: allow')).toBeVisible({ timeout: 30_000 })
    await expect(cards).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('side-question-turbo.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => undefined)
    rmSync(standIn, { force: true })
    await browser.close()
  }
})
