import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, showView, typeMessage } from './sandbox.ts'

// A scripted agent that answers `initialize` the way Claude's adapter does and reports the context use a message names
// (host/tests/fixtures/instructions_agent.py). Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/instructions_agent.py')

type Bot = { id: string; compaction: unknown }

/** The bot's Summarize long chats row, in the Agent card on the Settings tab of the details beside its chat. */
async function summarizeRow(page: Page, name: string) {
  await page.locator('.roster-row', { hasText: name }).click()
  const details = await openDetails(page, 'Settings')
  return details.locator('.value-row', { hasText: 'Summarize long chats' })
}

/** Auto, or Auto with the size the user's own agent settings give the bot's model. */
const autoLabel = /^(Auto \(default\)|Default · \d+K)$/

const menuRow = (page: Page, title: string | RegExp) => page.locator('.menu-row', { hasText: title })

/** The setting as the host keeps it: an update that changes nothing answers with the bot. */
const stored = async (page: Page, id: string) => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot.compaction

test('before its first reply a Claude Code bot offers only the three choices', async () => {
  const { browser, page } = await attach()
  const name = `Summarize e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'claude', connectors: [], skills: [], notify: false })).bot.id
    const row = await summarizeRow(page, name)
    const pill = row.locator('.choice-picker')
    await expect(pill).toHaveText('Auto (default)')
    await pill.click()
    for (const title of ['Auto (default)', 'Early', 'Near the limit']) await expect(menuRow(page, title)).toBeEnabled()
    await expect(menuRow(page, "Sizes show after the bot's next reply")).toBeDisabled()
    await expect(menuRow(page, 'Set a size')).toHaveCount(0)
    await menuRow(page, 'Early').click()
    await expect(pill).toHaveText('Early')
    await expect.poll(() => stored(page, botId!)).toBe('early')
    await pill.click()
    await menuRow(page, 'Auto (default)').click()
    await expect(pill).toHaveText('Auto (default)')
    await expect.poll(() => stored(page, botId!)).toBe('off')

    // Settings holds how the bot is set up; Details, what it does.
    const details = page.locator('.details-panel')
    await expect(details.locator('.value-row', { hasText: 'Workspace' })).toBeVisible()
    await showView(details, 'Details')
    await expect(row).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('once the agent tells its window, Set a size lists sizes by 100K and takes one typed', async () => {
  const { browser, page } = await attach()
  const name = `Summarize sizes e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const command = `${fixtureCommand(agent)} claude`
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot.id
    const row = await summarizeRow(page, name)
    await expect(row, 'a custom command shows it once it runs Claude').toHaveCount(0)

    await typeMessage(page, 'USAGE 10000 SIZE 1000000')
    const pill = row.locator('.choice-picker')
    // Auto reads the user's own Claude Code window for the model when they set one (`Default · 400K`).
    await expect(pill).toHaveText(autoLabel, { timeout: 20_000 })
    await pill.click()
    await menuRow(page, 'Set a size').click()
    await expect(menuRow(page, /^100K$/)).toBeVisible()
    await expect(menuRow(page, /^900K$/)).toBeAttached()
    await expect(menuRow(page, /^50K$/)).toHaveCount(0)
    await menuRow(page, /^100K$/).click()
    await expect(pill).toHaveText('100K')
    await expect.poll(() => stored(page, botId!)).toBe(100_000)

    // A size of one's own: typed in thousands, kept to the nearest 10K.
    await pill.click()
    await menuRow(page, 'Set a size').click()
    await menuRow(page, 'Custom size…').click()
    const field = page.locator('.dialog-field')
    await expect(field).toHaveAttribute('placeholder', '50–960')
    await expect(field).toHaveValue('100')
    await field.fill('354')
    await page.locator('.dialog-button', { hasText: 'Save' }).click()
    await expect(pill).toHaveText('350K')
    await expect.poll(() => stored(page, botId!)).toBe(350_000)

    // The submenu opens at the size picked, and its back row returns to the choices.
    await pill.click()
    await menuRow(page, 'Set a size').click()
    await expect(menuRow(page, 'Custom size…')).toHaveAttribute('aria-checked', 'true')
    await menuRow(page, 'Set a size').click()
    await menuRow(page, 'Near the limit').click()
    await expect(pill).toHaveText('Near the limit')
    await expect.poll(() => stored(page, botId!)).toBe('nearLimit')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("the chat's model panel sets it in its footer, Custom size above the panel", async () => {
  const { browser, page } = await attach()
  const name = `Summarize panel e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const command = `${fixtureCommand(agent)} claude`
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'USAGE 10000 SIZE 1000000')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText('ok', { exact: true })).toBeVisible({ timeout: 20_000 })
    const chip = page.locator('.thread-option[title="Model"]')
    const menu = page.locator('.model-picker .model-picker-compaction')
    await chip.click()
    await expect(menu).toHaveText(autoLabel)
    await menu.click()
    await menuRow(page, 'Set a size').click()
    await menuRow(page, /^300K$/).click()
    await expect(menu).toHaveText('300K')
    await expect.poll(() => stored(page, botId!)).toBe(300_000)

    // Custom size closes the panel, so its dialog isn't drawn under it.
    await menu.click()
    await menuRow(page, 'Set a size').click()
    await menuRow(page, 'Custom size…').click()
    await expect(page.locator('.model-picker')).toHaveCount(0)
    const field = page.locator('.dialog-field')
    await expect(field).toHaveValue('300')
    await field.fill('500')
    await page.locator('.dialog-button', { hasText: 'Save' }).click()
    await expect.poll(() => stored(page, botId!)).toBe(500_000)
    await chip.click()
    await expect(menu).toHaveText('500K')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a zero context reading before the real one is no summary, a real fall still is', async () => {
  const { browser, page } = await attach()
  const name = `Zero usage e2e ${Date.now()}`
  const notice = page.getByText('Earlier context was summarized to make room.')
  type Entry = { data: { text?: string; final?: boolean; compaction?: unknown } }
  const entries = async (botId: string) => (await api<{ entries: Entry[] }>(page, 'history', { botId, limit: 100 })).entries
  let botId: string | undefined
  try {
    // An agent that never reports compactions itself, so Codync reads one from a fall in its context use.
    const command = `${fixtureCommand(agent)} silent`
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    let replies = 0
    const send = async (text: string) => {
      await api(page, 'send', { botId, text })
      replies += 1
      await expect.poll(async () => (await entries(botId!)).filter((e) => e.data.final && e.data.text === 'ok').length,
        { timeout: 20_000 }).toBe(replies)
    }
    // Issue #496: a gateway's stream opens with `used: 0`, then settles on the real, growing figure.
    for (const used of [26_228, 27_466, 27_885, 32_537]) {
      await send('USAGE 0')
      await send(`USAGE ${used}`)
    }
    expect((await entries(botId)).filter((e) => e.data.compaction).length).toBe(0)
    await expect(notice).toHaveCount(0)

    // A real fall by more than half still counts; its notice stays out of the chat like every compaction line.
    await send('USAGE 9000')
    await expect.poll(async () => (await entries(botId!)).filter((e) => e.data.compaction).length).toBe(1)
    await expect(notice).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a bot on an agent Codync does not summarize for has no Summarize long chats row', async () => {
  const { browser, page } = await attach()
  const name = `Summarize gemini e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'gemini', connectors: [], skills: [], notify: false })).bot
    botId = bot.id
    expect(bot.compaction).toBeNull()
    const row = await summarizeRow(page, name)
    await expect(page.locator('.details-panel h3', { hasText: 'Agent' })).toBeVisible()
    await expect(row).toHaveCount(0)
    await page.locator('.thread-option[title="Model"]').click()
    await expect(page.locator('.model-picker')).toBeVisible()
    await expect(page.locator('.model-picker-compaction'), 'nor a menu in the model panel').toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
