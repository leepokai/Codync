import { test, expect, type Page } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agent } from './fallback-bot.ts'
import { agents, api, attach, dropLoginProfile, NO_STAND_INS, openDetails, sandbox, typeMessage } from './sandbox.ts'

// The installed `opencode` while this spec runs, first on the sandbox host's search path: the scripted agent of the
// other fallback specs, named after the login it runs on (that login's LOGIN key).
const standIn = resolve(__dirname, '../../../host/tests/fixtures/bin/opencode')

type Bot = { id: string; resting?: { reason: string; model?: string | null; loginProfile?: string | null }[] }

const QUOTA = { code: -32003, message: '额度已用完', data: { service: 'session', errorName: 'provider.quota', status: 429 } }

async function playOpenCode(page: Page) {
  writeFileSync(standIn, `#!/bin/sh\nexec ${agent('"${LOGIN:-own}"')}\n`)
  chmodSync(standIn, 0o755)
  // Never the OpenCode this computer has.
  await expect.poll(async () => (await agents(page)).find((a) => a.id === 'opencode')?.path).toBe(standIn)
}

async function openCodeBot(page: Page, name: string, model: string, fallbacks: object[]) {
  const { bot } = await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'opencode', model, connectors: [], skills: [], notify: false, fallbacks })
  return bot.id
}

/** While the file it returns is there, the provider of `bot`'s login `name` answers that its quota is used up. */
function useUp(bot: string, name: string) {
  const file = join(sandbox().home, 'bots', bot, 'workspace', `${name}.error.json`)
  writeFileSync(file, JSON.stringify(QUOTA))
  return file
}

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
  try {
    await playOpenCode(page)
    const limited = await openCodeBot(page, `Provider limit e2e ${stamp}`, model, [await login('Second'), await login('Third')])
    bots.push(limited)
    bots.push(await openCodeBot(page, `Unlimited provider e2e ${stamp}`, `other/mini-${stamp}`, []))
    await page.reload() // The window reads the logins when it loads.
    for (const name of ['own', 'Second']) useUp(limited, name)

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

// What ends that rest: the model answers again, or the user picks it. Every bot on it runs on it again then, though the
// hour it would rest isn't over.
test('a used-up model that answers again, or is picked in the message box, is passed over no more', async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const model = `gateway/again-${stamp}`
  const codex = [{ backend: 'codex', command: agent('standin'), model: null, modelOptions: {} }]
  const bots: string[] = []
  const add = async (name: string, on: string, fallbacks: object[]) => {
    const id = await openCodeBot(page, `${name} ${stamp}`, on, fallbacks)
    bots.push(id)
    return id
  }
  try {
    await playOpenCode(page)
    const alone = await add('No fallback e2e', model, [])
    await add('Same model e2e', model, codex)
    await add('Picks the model e2e', `other/mini-${stamp}`, codex)
    const chat = page.getByRole('log', { name: 'Messages' })
    const picker = page.locator('.model-picker')
    const open = (name: string) => page.locator('.roster-row', { hasText: `${name} ${stamp}` }).click()
    const answersItself = async () => {
      await typeMessage(page, 'Hello')
      await expect(chat.getByText('own answered')).toBeVisible({ timeout: 30_000 })
      await expect(chat.locator('.switch-divider')).toHaveCount(0)
    }
    // Its Agent row's panel says when the bot's own agent resets.
    const saysItRests = async (rests: boolean) => {
      await (await openDetails(page, 'Settings')).locator('.model-picker-field').first().click()
      await expect(picker).toBeVisible()
      await expect(picker.getByText(/^Usage resets/)).toHaveCount(rests ? 1 : 0)
      await page.keyboard.press('Escape')
      await expect(picker).toHaveCount(0)
    }

    // The bot without a fallback uses the model up for the `round`th time, so it rests for every bot on it. Its chat keeps
    // the notice of each round.
    const limit = async (round: number) => {
      const error = useUp(alone, 'own')
      await open('No fallback e2e')
      await typeMessage(page, 'Hello')
      await expect(chat.getByText(/^Will resend at/)).toHaveCount(round, { timeout: 30_000 })
      await open('Same model e2e')
      await saysItRests(true)
      return error
    }

    rmSync(await limit(1))
    await open('No fallback e2e')
    await answersItself()
    await open('Same model e2e')
    await saysItRests(false)
    await answersItself()

    await limit(2)
    await open('Picks the model e2e')
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    // Its login's seat names a model that rests there by its id, as the provider writes it (the first test's may too).
    await expect(picker.locator('.model-picker-agent.resting[title^="OpenCode"]')).toHaveAttribute('title', /· gateway\/[a-z]+-\d+ · Resets /)
    await picker.getByRole('combobox', { name: 'Search models' }).fill(model)
    await picker.getByRole('option', { name: model }).click()
    await page.keyboard.press('Escape')
    await expect(picker).toHaveCount(0)
    await answersItself()
    await saysItRests(false)
  } finally {
    // A model panel a failure left open would take the next spec's clicks.
    await page.keyboard.press('Escape').catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(standIn, { force: true })
    await browser.close()
  }
})
