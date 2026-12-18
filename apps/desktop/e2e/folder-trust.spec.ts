import { test, expect } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { api, attach } from './sandbox.ts'

// Cursor refuses a folder it never trusted ("Workspace Trust Required"): the chat asks on a card, Not now leaves it
// untrusted, the next message asks again, and Trust starts Cursor with its own --trust and answers the held message.
// The stand-in cursor-agent (host/tests/fixtures/trust_agent.py) leads the sandbox host's search path only while this
// spec runs.
const root = resolve(__dirname, '../../..')
const standIn = join(root, 'host/tests/fixtures/bin/cursor-agent')

test('a cursor bot asks before trusting its folder, and Trust answers the held message', async () => {
  test.skip(process.platform === 'win32', 'The stand-in agents are scripts: not on Windows.')
  test.setTimeout(120_000)
  writeFileSync(standIn, `#!/bin/sh\nexec python3 -X utf8 -u '${join(root, 'host/tests/fixtures/trust_agent.py')}' "$@"\n`)
  chmodSync(standIn, 0o755)
  const { browser, page } = await attach()
  const name = `Trust e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'cursor', connectors: [], skills: [], notify: false })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const card = page.locator('.request-card').last()

    await api(page, 'send', { botId, text: 'Hello' })
    await expect(card.getByRole('button', { name: 'Trust' })).toBeVisible({ timeout: 30_000 })
    await card.getByRole('button', { name: 'Not now' }).click()
    await expect(card.locator('.request-card-status', { hasText: /^Not trusted$/ })).toBeVisible()
    await expect(page.getByText(/didn't trust/).last()).toBeVisible()

    await api(page, 'send', { botId, text: 'Again' })
    const again = page.locator('.request-card', { has: page.getByRole('button', { name: 'Trust' }) })
    await expect(again).toHaveCount(1, { timeout: 30_000 })
    await again.getByRole('button', { name: 'Trust' }).click()
    await expect(page.locator('.request-card-status', { hasText: /^Trusted$/ })).toHaveCount(1)
    await expect(page.locator('.bubble', { hasText: 'cursor answered' })).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: test.info().outputPath('folder-trust.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => undefined)
    rmSync(standIn, { force: true })
    await browser.close()
  }
})
