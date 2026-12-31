import { test, expect, type Page } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agent } from './fallback-bot.ts'
import { agents, api, attach, dropLoginProfile, loginProfileRow, loginProfilesOf, NO_STAND_INS, openDetails, openLoginProfiles, openPage, typeMessage } from './sandbox.ts'

// The installed `opencode` while this spec runs, first on the sandbox host's search path: the scripted agent of the
// fallback specs, named after the key it was given (`own` without one).
const standIn = resolve(__dirname, '../../../host/tests/fixtures/bin/opencode')
const KEY = 'E2E_GATEWAY_KEY'
// What OpenCode answers when a provider refuses the key it got, or that it got none.
const REFUSED = { code: -32000, message: 'Authentication required: provider authentication required' }

type Bot = { id: string; cwd: string; loginProfile?: string | null }
type Entry = { data: { connectionRequest?: { kind?: string } } }

async function playOpenCode(page: Page) {
  writeFileSync(standIn, `#!/bin/sh\nexec ${agent(`"\${${KEY}:-own}"`)}\n`)
  chmodSync(standIn, 0o755)
  // Never the OpenCode this computer has.
  await expect.poll(async () => (await agents(page)).find((a) => a.id === 'opencode')?.path).toBe(standIn)
}

const signInCards = async (page: Page, botId: string) =>
  (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries.filter((e) => e.data.connectionRequest?.kind === 'agent').length

// #1690: a provider of the user's own OpenCode config reads its key from a variable only their terminal sets. The chat
// names the provider and the variable, a login profile that has it makes the bot answer, and a key that is there but
// refused is said to be wrong. Signing in to OpenCode helps with none of it, so no card asks for it.
test('a provider whose key the login lacks is named with its variable, and answers on a login profile that has it', async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Provider variable e2e ${stamp}`
  // A model of this run's own: the last run's refused one may still rest.
  const model = `gateway/glm-${stamp}`
  const logins: string[] = []
  let botId: string | undefined
  try {
    await playOpenCode(page)
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'opencode', model, connectors: [], skills: [], notify: false, fallbacks: [] })
    botId = bot.id
    writeFileSync(join(bot.cwd, 'opencode.json'), JSON.stringify({ provider: { gateway: { options: { apiKey: `{env:${KEY}}` } } } }))
    for (const key of ['own', 'wrong']) writeFileSync(join(bot.cwd, `${key}.error.json`), JSON.stringify(REFUSED))

    const chat = page.getByRole('log', { name: 'Messages' })
    const row = page.locator('.roster-row', { hasText: name })
    await row.click()
    await typeMessage(page, 'Hello')
    await expect(chat.getByText(`The request to the provider gateway failed. Its settings in OpenCode read ${KEY}, which agents Codync starts don't have`)).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: 'test-results/provider-variable-unset.png' })

    // What the message says to do: Add API key on OpenCode's card in Marketplace, with the variable.
    const before = new Set((await loginProfilesOf(page, 'opencode')).map((p) => p.id))
    const added = async () => (await loginProfilesOf(page, 'opencode')).find((p) => !before.has(p.id))
    await (await openLoginProfiles(page, { id: 'opencode' })).getByRole('button', { name: /Add API key/ }).click()
    await expect.poll(added).toBeTruthy()
    const keyed = await added()
    if (!keyed) return
    logins.push(keyed.id)
    await page.getByRole('button', { name: 'Add variable' }).click()
    await page.getByRole('textbox', { name: 'Variable name' }).last().fill(KEY)
    await page.locator('.login-profile-key').last().getByLabel('Value').fill('valid')
    await page.locator('.market-screen-header').getByRole('button', { name: 'Save' }).click()
    await expect(loginProfileRow(page, keyed.id)).toContainText(`API key · ${KEY}`)

    // Then pick that login profile for the bot, on the same model.
    await openPage(page, 'Bots')
    await row.click()
    await (await openDetails(page, 'Settings')).locator('.model-picker-field').first().click()
    const picker = page.locator('.model-picker[data-open]')
    // It has a name of its own ("Login profile 2") once it has a key.
    await picker.locator(`.model-picker-agent[aria-label="OpenCode · ${(await added())?.name}"]`).click()
    await picker.getByRole('combobox', { name: 'Search models' }).fill(model)
    await picker.getByRole('option', { name: model }).click()
    await page.keyboard.press('Escape')
    // Settings are saved a moment after the pick: a message sent before that still runs on the old login.
    await expect.poll(async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot.loginProfile).toBe(keyed.id)
    await typeMessage(page, 'Hello again')
    await expect(chat.getByText('valid answered')).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: 'test-results/provider-variable-set.png' })

    // A login that has the variable, with a key the provider refuses: the key is what's wrong.
    const { loginProfile: wrong } = await api<{ loginProfile: { id: string } }>(page, 'addLoginProfile', { backend: 'opencode', kind: 'apiKey' })
    logins.push(wrong.id)
    await api(page, 'setLoginProfileKeys', { loginProfile: wrong.id, vars: { [KEY]: 'wrong' } })
    await api(page, 'updateBot', { id: bot.id, loginProfile: wrong.id })
    await typeMessage(page, 'And now')
    const refused = chat.getByText('The provider gateway refused the request. Its key in OpenCode is missing or wrong')
    await expect(refused).toBeVisible({ timeout: 30_000 })
    await expect(refused).not.toContainText(KEY)
    await page.screenshot({ path: 'test-results/provider-variable-wrong.png' })

    await expect(chat.locator('.request-card')).toHaveCount(0)
    expect(await signInCards(page, bot.id)).toBe(0)
  } finally {
    // A model panel a failure left open would take the next spec's clicks.
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of logins) await dropLoginProfile(page, id).catch(() => {})
    rmSync(standIn, { force: true })
    await page.reload() // Leaves Marketplace, which would cover what the next spec clicks.
    await browser.close()
  }
})

// An address made of such a variable is none, so OpenCode asks no provider at all and says so in its own words. The chat
// names the variable all the same, and a bot with a fallback goes on to it.
test('a provider whose address the login lacks is named with its variable, and a bot with a fallback goes on', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const bots: string[] = []
  // As OpenCode's guide writes its config: with comments and trailing commas.
  const config = `{
    // My gateway
    "provider": { "gateway": { "options": { "baseURL": "{env:E2E_GATEWAY_URL}/v1", "apiKey": "mine", }, }, },
  }`
  const unsent = {
    code: -32603, message: 'Internal error: Invalid request URL: /v1/chat/completions',
    data: { service: 'session', errorName: 'provider.invalid-request' },
  }
  const say = async (name: string, fallbacks: object[]) => {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name: `${name} ${stamp}`, backend: 'opencode', command: agent('primary'), model: `gateway/glm-${stamp}`,
      connectors: [], skills: [], notify: false, fallbacks,
    })
    bots.push(bot.id)
    writeFileSync(join(bot.cwd, 'opencode.jsonc'), config)
    writeFileSync(join(bot.cwd, 'primary.error.json'), JSON.stringify(unsent))
    await page.locator('.roster-row', { hasText: `${name} ${stamp}` }).click()
    await typeMessage(page, 'Hello')
  }
  const chat = page.getByRole('log', { name: 'Messages' })
  try {
    await say('Provider address e2e', [])
    await expect(chat.getByText('The request to the provider gateway failed. Its settings in OpenCode read E2E_GATEWAY_URL, which agents Codync starts don\'t have')).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: 'test-results/provider-address-unset.png' })

    await say('Provider address moved on e2e', [{ backend: 'codex', command: agent('standin'), model: null, modelOptions: {} }])
    await expect(chat.getByText('standin answered')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.request-card')).toHaveCount(0)
    for (const id of bots) expect(await signInCards(page, id)).toBe(0)
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
