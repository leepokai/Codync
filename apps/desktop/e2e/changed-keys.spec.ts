import { test, expect, type Page } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { type Agent, api, attach, dropLoginProfile, loginProfileRow, NO_STAND_INS, openLoginProfiles, openPage, sandbox, standInAgent, typeMessage } from './sandbox.ts'

// A key the user changes in the app while a bot's agent runs with the old one: the agent holds its keys as variables of
// its process, so the bot's next message starts it again, in the same conversation (#1690). The stand-ins, which lead
// the sandbox host's search path only while their test runs, answer with the key they were started with.
test.skip(process.platform === 'win32', NO_STAND_INS)

const fixtures = resolve(__dirname, '../../../host/tests/fixtures')
const fixture = (script: string) => fixtureCommand(join(fixtures, script))

/** Puts `command` on the sandbox host's search path as the CLI `id`, for as long as `run` takes. */
async function withStandIn(page: Page, id: string, command: string, run: (agent: Agent) => Promise<void>) {
  const cli = join(fixtures, 'bin', id)
  writeFileSync(cli, `#!/bin/sh\nexec ${command}\n`)
  chmodSync(cli, 0o755)
  try {
    // Never one this computer has.
    await expect(async () => void (await standInAgent(page, id))).toPass()
    await page.reload()
    await run(await standInAgent(page, id))
  } finally {
    rmSync(cli, { force: true })
  }
}

/** A new API key login profile of `agent` holding `vars`. */
async function keyLogin(page: Page, agent: Agent, vars: Record<string, string>) {
  const { loginProfile } = await api<{ loginProfile: { id: string } }>(page, 'addLoginProfile', { backend: agent.id, kind: 'apiKey' })
  await api(page, 'setLoginProfileKeys', { loginProfile: loginProfile.id, vars })
  return loginProfile.id
}

/** Edit keys on login profile `id`, with `key` for its saved one (`saveKey`). */
async function editKey(page: Page, agent: Agent, id: string, key: string | null) {
  await openLoginProfiles(page, agent)
  await loginProfileRow(page, id).getByRole('button', { name: 'Edit keys' }).click()
  await saveKey(page, key)
}

/** In a login profile's open key form: types `key` over its saved one, or removes it (null), and saves. */
async function saveKey(page: Page, key: string | null) {
  const saved = page.locator('.login-profile-key').last()
  if (key === null) await saved.getByRole('button', { name: 'Remove' }).click()
  else await saved.getByLabel('Value').fill(key)
  const header = page.locator('.market-screen-header')
  await header.getByRole('button', { name: 'Save' }).click()
  await expect(header).toHaveCount(0)
}

const chat = (page: Page) => page.getByRole('log', { name: 'Messages' })

/** Opens the chat of the bot named `name`, sends `text` and waits for `answer`. */
async function ask(page: Page, name: string, text: string, answer: string) {
  await openPage(page, 'Bots')
  await page.locator('.roster-row', { hasText: name }).click()
  await typeMessage(page, text)
  await expect(chat(page).getByText(answer)).toBeVisible({ timeout: 30_000 })
}

/** The open chat says nothing of the restart: no card to sign in, no line of another agent. */
async function goesOn(page: Page) {
  await expect(chat(page).locator('.request-card, .switch-divider')).toHaveCount(0)
}

test('a key edited in a login profile answers the next message, and one on another profile runs on', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [edited, other] = [`Edited key e2e ${stamp}`, `Other key e2e ${stamp}`]
  const bots: string[] = []
  const logins: string[] = []
  try {
    await withStandIn(page, 'gemini', `${fixture('keyed_agent.py')} GEMINI_API_KEY`, async (gemini) => {
      for (const [name, key] of [[edited, 'old'], [other, 'other']] as const) {
        const loginProfile = await keyLogin(page, gemini, { GEMINI_API_KEY: key })
        logins.push(loginProfile)
        const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: gemini.id, loginProfile, connectors: [], skills: [], notify: false })
        bots.push(bot.id)
        await api(page, 'updateBot', { id: bot.id, mode: 'ask' })
      }
      const login = logins[0]!
      await ask(page, other, 'Which key?', 'other answered, 1 since it started, new session')
      await ask(page, edited, 'Which key?', 'old answered, 1 since it started, new session')

      await editKey(page, gemini, login, 'new')
      await ask(page, edited, 'And now?', 'new answered, 1 since it started, same session')
      await goesOn(page)
      await page.screenshot({ path: test.info().outputPath('edited.png') })
      await ask(page, other, 'And now?', 'other answered, 2 since it started, new session')

      // Edited while the bot works, it counts from the next message: the turn ends on the key it began with.
      await openPage(page, 'Bots')
      await page.locator('.roster-row', { hasText: edited }).click()
      await typeMessage(page, 'Change my notes [ask]')
      const allow = chat(page).locator('.permission-card .approval-answer', { hasText: /^\d*Allow$/ })
      await expect(allow).toBeVisible({ timeout: 30_000 })
      await editKey(page, gemini, login, 'newer')
      await openPage(page, 'Bots')
      await allow.click()
      await expect(chat(page).getByText('new answered, 2 since it started, same session')).toBeVisible({ timeout: 30_000 })
      await ask(page, edited, 'And after that?', 'newer answered, 1 since it started, same session')

      await editKey(page, gemini, login, null)
      await ask(page, edited, 'Without it?', 'no key answered, 1 since it started, same session')
      await goesOn(page)
      await page.screenshot({ path: test.info().outputPath('removed.png') })
    })
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of logins) await dropLoginProfile(page, id).catch(() => {})
    await browser.close()
  }
})

test("a login profile's refused key, replaced from its card, answers the message the card held", async () => {
  const { browser, page } = await attach()
  const name = `Refused key e2e ${Date.now()}`
  let botId: string | undefined
  let login: string | undefined
  try {
    await withStandIn(page, 'gemini', `${fixture('keyed_agent.py')} GEMINI_API_KEY`, async (gemini) => {
      login = await keyLogin(page, gemini, { GEMINI_API_KEY: 'old' })
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: gemini.id, loginProfile: login, connectors: [], skills: [], notify: false })
      botId = bot.id
      // The app hears of a login profile it didn't add itself once it reads the agents again.
      await page.reload()
      await ask(page, name, 'Which key?', 'old answered, 1 since it started, new session')
      await typeMessage(page, 'And today? [old expired]')
      await chat(page).locator('.request-card').getByRole('button', { name: 'Sign in' }).click({ timeout: 30_000 })
      await saveKey(page, 'new')
      await page.keyboard.press('Escape')
      await expect(page.getByRole('dialog')).toHaveCount(0)
      // The message the card held goes out again, to an agent that has the new key.
      await expect(chat(page).getByText('new answered, 1 since it started, same session')).toBeVisible({ timeout: 30_000 })
      await page.screenshot({ path: test.info().outputPath('held.png') })
    })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})

for (const { where, variable, vars } of [
  { where: "the agent's default login", variable: 'GEMINI_API_KEY', vars: null },
  // A login profile starts its agent with what is saved for the agent too, the login keys apart.
  { where: 'one of its login profiles', variable: 'GOOGLE_CLOUD_PROJECT', vars: { GEMINI_API_KEY: 'key' } },
]) {
  test(`a key saved again in an agent's sheet answers in a chat on ${where}`, async () => {
    const { browser, page } = await attach()
    const stamp = Date.now()
    const [refused, other] = [`Expired key e2e ${stamp}`, `Never refused e2e ${stamp}`]
    const bots: string[] = []
    let login: string | undefined
    try {
      await withStandIn(page, 'gemini', `${fixture('keyed_agent.py')} ${variable}`, async (gemini) => {
        const save = (key: string) => api(page, 'setAgentEnv', { backend: gemini.id, vars: { [variable]: key } })
        try {
          await save('old')
          if (vars) login = await keyLogin(page, gemini, vars)
          for (const [name, loginProfile] of [[refused, undefined], [other, login]] as const) {
            const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: gemini.id, loginProfile, connectors: [], skills: [], notify: false })
            bots.push(bot.id)
            await ask(page, name, 'Which key?', 'old answered, 1 since it started, new session')
          }

          // The provider refuses the old key in one chat, whose card opens the sheet: its message goes out again.
          await openPage(page, 'Bots')
          await page.locator('.roster-row', { hasText: refused }).click()
          await typeMessage(page, 'And today? [old expired]')
          await chat(page).locator('.request-card').getByRole('button', { name: 'Sign in' }).click({ timeout: 30_000 })
          const sheet = page.getByRole('dialog')
          await sheet.getByRole('button', { name: 'Stand-in key' }).click()
          await sheet.getByLabel('Stand-in key').fill('new')
          await sheet.getByRole('button', { name: 'Save', exact: true }).click()
          await expect(sheet.getByText('Signed in.', { exact: true })).toBeVisible({ timeout: 30_000 })
          await page.keyboard.press('Escape')
          await expect(sheet).toHaveCount(0)
          await expect(chat(page).getByText('new answered, 1 since it started, same session')).toBeVisible({ timeout: 30_000 })
          await page.screenshot({ path: test.info().outputPath('refused.png') })

          // The other was refused nothing: its agent still ran on the old key.
          await ask(page, other, 'And you?', 'new answered, 1 since it started, same session')
          await goesOn(page)
          await page.screenshot({ path: test.info().outputPath('never-refused.png') })
        } finally {
          await save('')
        }
      })
    } finally {
      for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
      if (login) await dropLoginProfile(page, login).catch(() => {})
      await browser.close()
    }
  })
}

test('a bot whose provider refused a wrong key answers once the key is corrected', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Wrong key e2e ${stamp}`
  let botId: string | undefined
  let login: string | undefined
  try {
    await withStandIn(page, 'opencode', `${fixture('relay_agent.py')} "$GATEWAY_KEY"`, async (openCode) => {
      login = await keyLogin(page, openCode, { GATEWAY_KEY: 'wrong' })
      // A model of this run's own: the last run's refused one may still rest.
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
        name, backend: openCode.id, loginProfile: login, model: `gateway/glm-${stamp}`, connectors: [], skills: [], notify: false,
      })
      botId = bot.id
      const refusal = { code: -32000, message: 'Authentication required: provider authentication required' }
      writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'wrong.error.json'), JSON.stringify(refusal))
      await ask(page, name, 'Hello', 'The provider gateway refused the request.')
      await editKey(page, openCode, login, 'right')
      await ask(page, name, 'Hello again', 'right answered')
      await goesOn(page)
      await page.screenshot({ path: test.info().outputPath('corrected.png') })
    })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})
