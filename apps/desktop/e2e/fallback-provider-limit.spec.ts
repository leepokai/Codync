import { test, expect } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agent } from './fallback-bot.ts'
import { agents, api, attach, dropLoginProfile, NO_STAND_INS, openDetails, sandbox, typeMessage } from './sandbox.ts'

// The installed `opencode` while this spec runs, first on the sandbox host's search path: the scripted agent of the
// other fallback specs, named after the login it runs on (that login's LOGIN key).
const standIn = resolve(__dirname, '../../../host/tests/fixtures/bin/opencode')

type Bot = { id: string; resting?: { reason: string; model?: string | null; loginProfile?: string | null }[] }

// #1690: OpenCode 2 says that a provider's quota is used up only in its error's data, beside the provider's own words.
// The bot tries each of its OpenCode logins in order, its card says which of them rest until when, and only the used-up
// model rests there: a bot on another of OpenCode's providers still answers.
test('a used-up provider moves the bot from one OpenCode login to the next, and its card says which rest', async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  const { browser, page } = await attach()
  const stamp = Date.now()
  // Models of this run's own: the last run's used-up one may still rest on the computer's own login.
  const model = `gateway/glm-${stamp}`
  const bots: string[] = []
  const logins: string[] = []
  const login = async (name: string) => {
    const { loginProfile: { id } } = await api<{ loginProfile: { id: string } }>(page, 'addLoginProfile', { backend: 'opencode', kind: 'apiKey' })
    logins.push(id)
    await api(page, 'renameLoginProfile', { backend: 'opencode', loginProfile: id, name })
    await api(page, 'setLoginProfileKeys', { loginProfile: id, vars: { LOGIN: name } })
    return { backend: 'opencode', loginProfile: id, model, modelOptions: {} }
  }
  const openCode = async (name: string, on: string, fallbacks: object[]) => {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name: `${name} ${stamp}`, backend: 'opencode', model: on, connectors: [], skills: [], notify: false, fallbacks,
    })
    bots.push(bot.id)
    return bot.id
  }
  try {
    writeFileSync(standIn, `#!/bin/sh\nexec ${agent('"${LOGIN:-own}"')}\n`)
    chmodSync(standIn, 0o755)
    // Never the OpenCode this computer has.
    await expect.poll(async () => (await agents(page)).find((a) => a.id === 'opencode')?.path).toBe(standIn)
    const limited = await openCode('Provider limit e2e', model, [await login('Second'), await login('Third')])
    await openCode('Unlimited provider e2e', `other/mini-${stamp}`, [])
    await page.reload() // The window reads the logins when it loads.
    const quota = { code: -32003, message: '额度已用完', data: { service: 'session', errorName: 'provider.quota', status: 429 } }
    for (const name of ['own', 'Second']) {
      writeFileSync(join(sandbox().home, 'bots', limited, 'workspace', `${name}.error.json`), JSON.stringify(quota))
    }

    const chat = page.getByRole('log', { name: 'Messages' })
    await page.locator('.roster-row', { hasText: `Provider limit e2e ${stamp}` }).click()
    await typeMessage(page, 'Hello')
    await expect(chat.getByText('Third answered')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.switch-divider')).toHaveText([
      /OpenCode.*OpenCode \(Second\).*Usage limit · Resets/, /OpenCode \(Second\).*OpenCode \(Third\).*Usage limit · Resets/,
    ])
    const { bot } = await api<{ bot: Bot }>(page, 'updateBot', { id: limited })
    // Only models rest, no login; an earlier run's may still be listed.
    expect(bot.resting?.filter((r) => r.model === model).map((r) => [r.loginProfile, r.reason])).toEqual([[null, 'usageLimit'], [logins[0], 'usageLimit']])
    expect(bot.resting?.filter((r) => !r.model)).toEqual([])

    const panel = await openDetails(page, 'Settings')
    await expect(panel.getByText(/^Using OpenCode \(Third\): OpenCode \(.+\) reached its usage limit, resets/)).toBeVisible()
    const rows = panel.locator('.fallback-row')
    await expect(rows.nth(0)).toContainText(/Second.*Usage resets/s)
    await expect(rows.nth(1)).toContainText(/Third.*In use/s)
    await expect(rows.nth(1).locator('.fallback-rest')).toHaveCount(0)
    await page.screenshot({ path: 'test-results/fallback-provider-limit.png' })

    await page.locator('.roster-row', { hasText: `Unlimited provider e2e ${stamp}` }).click()
    await typeMessage(page, 'Hello')
    await expect(chat.getByText('own answered')).toBeVisible({ timeout: 30_000 })
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of logins) await dropLoginProfile(page, id)
    rmSync(standIn, { force: true })
    await browser.close()
  }
})
