import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, typeMessage } from './sandbox.ts'

// A scripted agent that calls a host tool for `CHAT <tool> <arguments>` and replies with what it returned; a
// `modes.json` in its folder is the session modes it lists (host/tests/fixtures/team_agent.py).
const teamAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')

/** A port nothing listens on yet, below the range the system picks from. */
const freePort = () => 20_000 + Math.floor(Math.random() * 10_000)
// sleep-ok: the fixture process holds its port until the host kills it
const server = (port: number) => `python3 -c "import socket, time; s = socket.create_server(('127.0.0.1', ${port})); time.sleep(3600)"`
const ask = (port: number) => `CHAT start_dev_server ${JSON.stringify({ command: server(port), name: `web ${port}` })}`

type Entry = { kind: string; data: { status?: string; title?: string; text?: string; final?: boolean } }
const history = async (page: Page, botId: string) => (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries
const cards = async (page: Page, botId: string) => (await history(page, botId)).filter((e) => e.kind === 'permission' && e.data.title === 'Start a dev server')
const replies = async (page: Page, botId: string) => (await history(page, botId)).filter((e) => e.kind === 'agent' && e.data.final).map((e) => e.data.text ?? '')

/** Picks `mode` in the permission control at the bottom right of the bot settings' model panel. */
async function pickInSettings(page: Page, mode: string) {
  await page.locator('.details-panel .model-picker-field').click()
  const control = page.locator('.model-picker .model-picker-permissions')
  await control.click()
  // Its name is the mode's label, then what it does.
  await page.getByRole('menuitemradio', { name: new RegExp(`^${mode}`) }).click()
  await expect(control).toContainText(mode)
  await page.keyboard.press('Escape')
  // The agent's row in Settings shows the mode the footer set, so the setting can be found from there (#1102).
  await expect(page.locator('.details-panel .model-picker-field-mode')).toHaveText(mode)
}

test('the agent\'s mode alone approves: a dev server starts with no card in a mode that asks nothing, and waits on one otherwise', async () => {
  // Five agent turns, each waited on for up to 40 s.
  test.setTimeout(240_000)
  const { browser, page } = await attach()
  const name = `Permissions e2e ${Date.now()}`
  let botId: string | undefined
  let modedId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(teamAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    // Settings has no Permissions row of its own: the one control is the model panel's.
    await expect(page.locator('.details-panel .value-row', { hasText: /^Permissions/ })).toHaveCount(0)
    // Its row shows the mode before the panel opens: a new bot in Auto, on an agent without modes, works as Ask me.
    await expect(page.locator('.details-panel .model-picker-field-mode')).toHaveText('Ask me')

    // A custom command lists no modes: Codync's two, in the panel's footer. Approve automatically asks nothing.
    await pickInSettings(page, 'Approve automatically')
    await expect.poll(async () => (await api<{ bot: { mode: string } }>(page, 'updateBot', { id: botId })).bot.mode).toBe('approveAll')
    const free = freePort()
    await typeMessage(page, ask(free))
    await expect.poll(() => replies(page, botId!), { timeout: 40_000 }).toContainEqual(expect.stringMatching(/^Done: /))
    expect(await cards(page, botId)).toHaveLength(0)

    // Ask me: the same start waits on a card in the chat.
    await pickInSettings(page, 'Ask me')
    await expect.poll(async () => (await api<{ bot: { mode: string } }>(page, 'updateBot', { id: botId })).bot.mode).toBe('ask')
    const asked = freePort()
    await typeMessage(page, ask(asked))
    await expect(page.locator('.permission-card', { hasText: 'Start a dev server' })).toBeVisible({ timeout: 40_000 })
    await page.locator('.permission-card', { hasText: 'Start a dev server' }).getByRole('button', { name: 'Deny' }).click()
    await expect.poll(() => replies(page, botId!), { timeout: 40_000 }).toContainEqual(expect.stringMatching(/^Refused: .*didn't allow/))

    // The agent's own modes rank the same way: Bypass permissions asks nothing, Plan asks. The agent lists its modes
    // when its session starts, so a second bot gets them before its first message.
    const moded = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name: `${name} modes`, backend: 'custom', command: fixtureCommand(teamAgent), connectors: [], skills: [], notify: false,
    })
    modedId = moded.bot.id
    const modes = ['bypassPermissions', 'default', 'plan'].map((id) => ({ id, name: id }))
    writeFileSync(join(moded.bot.cwd, 'modes.json'), JSON.stringify({ modes: { currentModeId: 'default', availableModes: modes } }))
    let done = 0
    for (const [mode, card] of [['bypassPermissions', false], ['plan', true]] as const) {
      await api(page, 'updateBot', { id: modedId, mode })
      const before = (await cards(page, modedId)).length
      await api(page, 'send', { botId: modedId, text: ask(freePort()) })
      if (card) {
        await expect.poll(async () => (await cards(page, modedId!)).length, { timeout: 40_000 }).toBe(before + 1)
      } else {
        done += 1
        await expect.poll(async () => (await replies(page, modedId!)).filter((r) => r.startsWith('Done: ')).length, { timeout: 40_000 }).toBe(done)
        expect((await cards(page, modedId)).length).toBe(before)
      }
    }
  } finally {
    // Deleting the bot stops its servers too.
    for (const id of [botId, modedId]) if (id) await api(page, 'deleteBot', { botId: id }).catch(() => {})
    await browser.close()
  }
})

/** Presses `choice` on the next "Start a dev server" card in the same moment the app draws it, before the host may have
 * linked the card to what it starts. */
const pressAsItShows = (page: Page, choice: 'Allow once' | 'Deny') => page.evaluate((choice) => {
  const press = () => {
    for (const card of document.querySelectorAll('.permission-card')) {
      const button = [...card.querySelectorAll('button')].find((b) => b.querySelector('.decision-option-label')?.textContent === choice)
      if (!button || !card.textContent?.includes('Start a dev server')) continue
      observer.disconnect()
      button.click()
      return
    }
  }
  const observer = new MutationObserver(press)
  observer.observe(document.body, { childList: true, subtree: true })
}, choice)

test('an approval card pressed the moment it shows counts: Allow starts the server, Deny does not', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Quick press e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(teamAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'updateBot', { id: botId, mode: 'ask' })
    const row = page.locator('.roster-row', { hasText: name })
    await row.click()

    for (const [choice, outcome] of [['Allow once', /^Done: /], ['Deny', /^Refused: .*didn't allow/]] as const) {
      const port = freePort()
      await pressAsItShows(page, choice)
      await typeMessage(page, ask(port))
      await expect.poll(async () => (await replies(page, botId!)).at(-1) ?? '', { timeout: 40_000 }).toMatch(outcome)
      expect((await cards(page, botId)).at(-1)?.data.status).toBe('answered')
      await expect(row.locator('[data-dot="needsYou"]')).toHaveCount(0)
      const { servers } = await api<{ servers: { command: string; status: string }[] }>(page, 'chatCall', { botId, name: 'list_dev_servers', arguments: {} })
      expect(servers.filter((s) => s.command === server(port)).map((s) => s.status)).toEqual(choice === 'Allow once' ? ['running'] : [])
    }
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('the chat shows the session stand-in without overwriting a more permissive saved mode', async () => {
  const { browser, page } = await attach()
  const name = `Permission stand-in e2e ${Date.now()}`
  const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(teamAgent), mode: 'bypassPermissions', connectors: [], skills: [], notify: false,
  })
  try {
    // This session only offers Read-only and Default. A stale id must never be taken as evidence of Full access.
    const availableModes = [{ id: 'read-only', name: 'Read-only' }, { id: 'workspace', name: 'Default' }]
    writeFileSync(join(bot.cwd, 'modes.json'), JSON.stringify({ modes: { currentModeId: 'read-only', availableModes } }))
    await api(page, 'send', { botId: bot.id, text: 'Hello' })
    const current = async () => (await api<{ bot: { mode: string; runningMode?: string } }>(page, 'updateBot', { id: bot.id })).bot
    await expect.poll(async () => (await current()).runningMode, { timeout: 40_000 }).toBe('workspace')
    expect((await current()).mode).toBe('bypassPermissions')
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    // Custom commands have no shared catalog. The host's confirmed id is shown as-is.
    await expect(page.locator('.model-picker .model-picker-permissions')).toContainText('workspace')
    await page.screenshot({ path: 'test-results/permission-stand-in.png' })
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await api(page, 'deleteBot', { botId: bot.id }).catch(() => {})
    await browser.close()
  }
})
