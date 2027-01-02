import { test, expect, type Page } from '@playwright/test'
import { chmodSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, jsonLines, leaveAlone, openDetails, typeMessage } from './sandbox.ts'
import type { IdleAdvice } from '../src/shared/models.ts'

// A scripted agent that answers `initialize` the way Claude's adapter does and reports the context use a message names
// (host/tests/fixtures/instructions_agent.py). Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/instructions_agent.py')

type Bot = { id: string; compaction: unknown }

/** The bot's Summarize long chats menu, in the middle of the footer of the model panel its Settings' agent row opens
 *  (Settings in the details beside its chat); Settings has no row of its own for it. */
async function settingsMenu(page: Page, name: string) {
  await page.locator('.roster-row', { hasText: name }).click()
  const details = await openDetails(page, 'Settings')
  await expect(details.locator('.value-row', { hasText: 'Summarize long chats' }), 'one place: the model panel').toHaveCount(0)
  await details.locator('.model-picker-field').click()
  return page.locator('.model-picker .model-picker-compaction')
}

/** Auto: plain, or the size the user's own agent settings give the bot's model. */
const autoLabel = /^(Auto|\d+K)$/

const menuRow = (page: Page, title: string | RegExp) => page.locator('.menu-row', { hasText: title })

/** The panel's footer holds its controls side by side: nothing overflows it, and none overlaps the next. */
async function expectFooterFits(page: Page) {
  const footer = page.locator('.model-picker-footer')
  expect(await footer.evaluate((el) => el.scrollWidth <= el.clientWidth), 'the footer does not overflow').toBe(true)
  const outer = (await footer.boundingBox())!
  const boxes = await footer.locator('.model-picker-speed, .model-picker-footer-menu').evaluateAll((els) =>
    els.map((el) => { const r = el.getBoundingClientRect(); return { left: r.left, right: r.right } }))
  expect(boxes.length).toBeGreaterThanOrEqual(2)
  for (const [i, box] of boxes.entries()) {
    expect(box.left).toBeGreaterThanOrEqual(outer.x - 0.5)
    expect(box.right).toBeLessThanOrEqual(outer.x + outer.width + 0.5)
    if (i > 0) expect(box.left, 'controls do not overlap').toBeGreaterThanOrEqual(boxes[i - 1].right - 0.5)
  }
}

/** The setting as the host keeps it: an update that changes nothing answers with the bot. */
const stored = async (page: Page, id: string) => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot.compaction

test('before its first reply a Claude Code bot offers only the three choices, in the middle of the panel footer', async () => {
  const { browser, page } = await attach()
  const name = `Summarize e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'claude', connectors: [], skills: [], notify: false })).bot.id
    const pill = await settingsMenu(page, name)
    await expect(pill).toHaveText(autoLabel)
    // Its tooltip names the setting and says what the choices do.
    await expect(pill).toHaveAttribute('title', /^Summarize long chats: .*\nAuto leaves it to the agent/)
    // Between Standard | Fast and Permissions, roughly centered in the footer.
    const footer = await page.locator('.model-picker-footer').boundingBox()
    const box = await pill.boundingBox()
    expect(Math.abs(box!.x + box!.width / 2 - (footer!.x + footer!.width / 2))).toBeLessThan(40)
    await pill.click()
    for (const title of ['Auto (default)', 'Early', 'Near the limit']) await expect(menuRow(page, title)).toBeEnabled()
    await expect(menuRow(page, "Sizes show after the bot's next reply")).toBeDisabled()
    await expect(menuRow(page, 'Set a size')).toHaveCount(0)
    await menuRow(page, 'Early').click()
    await expect(pill).toHaveText('Early')
    await expect.poll(() => stored(page, botId!)).toBe('early')
    await pill.click()
    await menuRow(page, 'Auto (default)').click()
    await expect(pill).toHaveText(autoLabel)
    await expect.poll(() => stored(page, botId!)).toBe('off')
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
    const pill = await settingsMenu(page, name)
    await expect(pill, 'a custom command shows it once it runs Claude').toHaveCount(0)
    await page.keyboard.press('Escape')

    await typeMessage(page, 'USAGE 10000 SIZE 1000000')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText('ok', { exact: true })).toBeVisible({ timeout: 20_000 })
    await page.locator('.details-panel .model-picker-field').click()
    // Auto reads the user's own Claude Code window for the model when they set one (`400K`).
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
    await expect.poll(() => stored(page, botId!)).toBe(350_000)
    // Custom size closed the panel, so its dialog isn't drawn under it.
    await page.locator('.details-panel .model-picker-field').click()
    await expect(pill).toHaveText('350K')

    // The submenu opens at the size picked, and its back row returns to the choices.
    await pill.click()
    await menuRow(page, 'Set a size').click()
    await expect(menuRow(page, 'Custom size…')).toHaveAttribute('aria-checked', 'true')
    await menuRow(page, 'Set a size').click()
    await menuRow(page, 'Near the limit').click()
    await expect(pill).toHaveText('Near the limit')
    await expect.poll(() => stored(page, botId!)).toBe('nearLimit')

    // The longest choice beside the longest permissions label still fits the footer.
    await page.locator('.model-picker .model-picker-permissions').click()
    await page.getByRole('menuitemradio', { name: /^Approve automatically/ }).click()
    await expect(page.locator('.model-picker .model-picker-permissions')).toContainText('Approve automatically')
    await expectFooterFits(page)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('any ACP agent gets the menu once it tells its window, not only Claude Code or Codex', async () => {
  const { browser, page } = await attach()
  const name = `Summarize ACP e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // An agent answering `initialize` as plain ACP, listing `/compress` the way Qwen Code does.
    const command = `${fixtureCommand(agent)} listing`
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot.id
    const pill = await settingsMenu(page, name)
    await expect(pill, 'not before it tells its window').toHaveCount(0)
    await page.keyboard.press('Escape')

    await typeMessage(page, 'USAGE 10000 SIZE 1000000')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText('ok', { exact: true })).toBeVisible({ timeout: 20_000 })
    await page.locator('.details-panel .model-picker-field').click()
    await expect(pill).toHaveText(autoLabel, { timeout: 20_000 })
    await pill.click()
    await menuRow(page, 'Early').click()
    await expect(pill).toHaveText('Early')
    await expect.poll(() => stored(page, botId!)).toBe('early')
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

test('a size too small for what a summary leaves is raised, and the chat says so', async () => {
  const { browser, page } = await attach()
  const name = `Size too small e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const command = `${fixtureCommand(agent)} claude`
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot.id
    await api(page, 'updateBot', { id: botId, compaction: 200_000 })
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    const raised = chat.getByText(/^A summary still left about .+ tokens in this conversation/)

    await typeMessage(page, 'COMPACT_NOW USAGE 60000 SIZE 1000000')
    await expect(chat.getByText('ok', { exact: true })).toHaveCount(1, { timeout: 20_000 })
    await expect(raised, 'a summary that made room changes nothing').toHaveCount(0)

    // Issue #1626: 154k left at 200k filled up again at once, until Claude Code gave up and blamed a large file.
    await typeMessage(page, 'COMPACT_NOW USAGE 154000 SIZE 1000000 THRASH')
    await expect(raised).toHaveText('A summary still left about 154K tokens in this conversation, too close to the 200K set in “Summarize long chats”. From the next message on, it is summarized at 290K instead.', { timeout: 20_000 })
    await expect(chat.getByText(/the 200K set in “Summarize long chats” is too small for it\. It is summarized at 290K from now on\./)).toBeVisible()
    await expect(chat.getByText(/Autocompact is thrashing/)).toHaveCount(0)

    // The conversation goes on, and the size the user picked stays theirs.
    await typeMessage(page, 'go on')
    await expect(chat.getByText('ok', { exact: true })).toHaveCount(2, { timeout: 20_000 })
    await page.locator('.thread-option[title="Model"]').click()
    await expect(page.locator('.model-picker .model-picker-compaction')).toHaveText('200K')
    expect(await stored(page, botId)).toBe(200_000)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("the chat's model panel switches Compact while idle, and a Claude bot has no Keep the cache warm", async () => {
  const { browser, page } = await attach()
  const name = `Summarize idle e2e ${Date.now()}`
  let botId: string | undefined
  type Switches = { idleCompaction: boolean | null; idleCompactionVia: string | null; cacheWarming: boolean | null; cacheWarmingFrom: string | null }
  const switches = async () => (await api<{ bot: Switches }>(page, 'updateBot', { id: botId })).bot
  try {
    const bot = (await api<{ bot: Bot & Switches }>(page, 'createBot', { name, backend: 'claude', connectors: [], skills: [], notify: false })).bot
    botId = bot.id
    expect(bot.idleCompaction, 'on by default').toBe(true)
    expect(bot.idleCompactionVia, "Claude Code's own command").toBe('/compact')
    expect(bot.cacheWarming, 'Claude Code sends no keep-warm pings').toBeNull()
    expect(bot.cacheWarmingFrom).toBeNull()
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.thread-option[title="Model"]').click()
    const menu = page.locator('.model-picker[data-open] .model-picker-compaction')
    await expect(menu).toHaveAttribute('title', /\nCompact while idle: On · Codync runs .+'s own \/compact\nIdle time: Recommended · .+\nChat size: Recommended · 100K$/)
    await menu.click()
    const idle = menuRow(page, 'Compact while idle')
    await expect(idle).toHaveAttribute('aria-checked', 'true')
    await expect(idle).toContainText(/On · Codync runs .+'s own \/compact/)
    await expect(menuRow(page, 'Keep the cache warm')).toHaveCount(0)
    await idle.click()
    await expect.poll(async () => (await switches()).idleCompaction).toBe(false)
    await expect(menu).toHaveAttribute('title', /\nCompact while idle: Off$/)
    await menu.click()
    await expect(idle).toHaveAttribute('aria-checked', 'false')
    await expect(idle).toContainText('Off')
    await idle.click()
    await expect.poll(async () => (await switches()).idleCompaction).toBe(true)
    await expect(menu).toHaveAttribute('title', /\nCompact while idle: On · Codync runs .+'s own \/compact\nIdle time: Recommended · .+\nChat size: Recommended · 100K$/)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('under Compact while idle its time and size are the recommended ones with the reason, one picked or one typed', async () => {
  const { browser, page } = await attach()
  const name = `Idle time e2e ${Date.now()}`
  let botId: string | undefined
  type Idle = { idleCompaction: boolean; idleCompactionAfter: number | null; idleCompactionSize: number | null; idleCompactionAdvice: IdleAdvice | null }
  const kept = async () => (await api<{ bot: Idle }>(page, 'updateBot', { id: botId })).bot
  const own = async () => { const bot = await kept(); return [bot.idleCompactionAfter, bot.idleCompactionSize] }
  const panel = page.locator('.thread-option[title="Model"]')
  const menu = page.locator('.model-picker[data-open] .model-picker-compaction')
  const time = menuRow(page, 'Idle time')
  const size = menuRow(page, 'Chat size')
  /** Types `text` into the dialog open over the closed panel, then opens the menu again. */
  const type = async (text: string) => {
    await expect(page.locator('.model-picker'), "the dialog isn't drawn under the panel").toHaveCount(0)
    await page.locator('.dialog-field').fill(text)
    await page.locator('.dialog-button', { hasText: 'Save' }).click()
    await panel.click()
    await menu.click()
  }
  try {
    const command = `${fixtureCommand(agent)} claude`
    botId = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'USAGE 10000 SIZE 1000000')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText('ok', { exact: true })).toBeVisible({ timeout: 20_000 })
    await panel.click()
    await menu.click()

    // The recommended ones say their numbers in the menu, and why inside: no turn has reported a time yet, so it is the
    // provider's docs, with the day they were read (an hour on a plan, five minutes with a key).
    const advice = (await kept()).idleCompactionAdvice!
    expect(advice.time.reason).toMatch(/^Anthropic's docs \(\d{4}-\d{2}-\d{2}\) say the cache lasts .+\.$/)
    expect(await own()).toEqual([null, null])
    await expect(time).toContainText(`Recommended · ${advice.time.text}`)
    await expect(size).toContainText('Recommended · 100K')
    await time.click()
    const recommended = menuRow(page, /^Recommended/)
    await expect(recommended).toHaveAttribute('aria-checked', 'true')
    // Its date never breaks over two lines.
    await expect(recommended).toContainText(advice.time.reason.replaceAll('-', '\u2011'))
    // A time past the cache says what it costs before it is picked, and in the menu after.
    const late = 'The cache is gone by then, so the summary costs more.'
    await expect(page.locator('.menu-heading', { hasText: late })).toBeVisible()
    await menuRow(page, /^2 hours/).click()
    await expect.poll(own).toEqual([120, null])
    await menu.click()
    await expect(time).toContainText(`2 hours · ${late}`)

    // One typed, in minutes, held to what the host takes.
    await time.click()
    await menuRow(page, 'Custom time…').click()
    await expect(page.locator('.dialog-field')).toHaveAttribute('placeholder', '5–1440')
    await expect(page.locator('.dialog-field')).toHaveValue('120')
    await type('2')
    await expect.poll(own).toEqual([5, null])
    await expect(time).toContainText('5 minutes')

    // The size the same way, in the sizes the window has; a small one says it doesn't pay.
    await size.click()
    await expect(recommended).toContainText(advice.size.reason)
    // This menu is longer than its room: it scrolls, and still draws the lines around its sizes.
    const sizes = page.locator('.menu-panel').filter({ has: page.locator('.menu-row', { hasText: 'Custom size…' }) })
    expect(await sizes.evaluate((el) => el.scrollHeight > el.clientHeight), 'the menu scrolls').toBe(true)
    expect(await sizes.locator('.menu-divider').evaluateAll((els) => els.map((el) => el.getBoundingClientRect().height > 0))).toEqual([true, true])
    await menuRow(page, /^200K$/).click()
    await expect.poll(own).toEqual([5, 200_000])
    await menu.click()
    await size.click()
    await menuRow(page, 'Custom size…').click()
    await expect(page.locator('.dialog-field')).toHaveValue('200')
    await type('84')
    await expect.poll(own).toEqual([5, 80_000])
    await expect(size).toContainText('80K · Below 100K, a summary costs more than it saves.')

    // They go with the switch and come back with it as they were; Summarize long chats never moved.
    await menuRow(page, 'Compact while idle').click()
    await expect.poll(async () => (await kept()).idleCompaction).toBe(false)
    await menu.click()
    await expect(menuRow(page, 'Compact while idle')).toBeVisible()
    await expect(time).toHaveCount(0)
    await expect(size).toHaveCount(0)
    await menuRow(page, 'Compact while idle').click()
    await expect(menu).toHaveAttribute('title', /\nIdle time: 5 minutes\nChat size: 80K · Below 100K/)
    expect(await own()).toEqual([5, 80_000])
    expect(await stored(page, botId)).toBe('off')

    // And back to the recommended ones.
    await menu.click()
    await time.click()
    await recommended.click()
    await menu.click()
    await size.click()
    await recommended.click()
    await expect.poll(own).toEqual([null, null])

    // A turn that reports what its cache writes were for is believed over the docs: the time and its reason follow it.
    const reported = "Claude Code reports that this chat's cache lasts 5 minutes."
    await panel.click()
    await typeMessage(page, 'WROTE 5m')
    await expect.poll(async () => (await kept()).idleCompactionAdvice!.time).toMatchObject({ text: 'When you come back', reason: reported })
    await panel.click()
    await menu.click()
    await expect(time).toContainText('Recommended · When you come back')
    await time.click()
    await expect(recommended).toContainText(reported)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a bot on an agent Codync does not summarize for has no Summarize long chats menu', async () => {
  const { browser, page } = await attach()
  const name = `Summarize gemini e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // On the scripted agent: Gemini CLI's own would be a real agent where it's installed.
    const bot = (await api<{ bot: Bot }>(page, 'createBot', { name, backend: 'gemini', command: fixtureCommand(agent), connectors: [], skills: [], notify: false })).bot
    botId = bot.id
    expect(bot.compaction).toBeNull()
    const menu = await settingsMenu(page, name)
    await expect(page.locator('.model-picker')).toBeVisible()
    await expect(menu, 'none in Settings\' panel').toHaveCount(0)
    await page.keyboard.press('Escape')
    await page.locator('.thread-option[title="Model"]').click()
    // The open panel: Settings' one fades out beside it for a moment.
    await expect(page.locator('.model-picker[data-open]')).toBeVisible()
    await expect(page.locator('.model-picker-compaction'), 'nor a menu in the model panel').toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

/** A bot of the scripted agent in `mode` with its chat open, sending through the composer. `sent` lists what its agent
 *  was prompted with, the host's own `/compact` included. */
async function chatWith(page: Page, name: string, mode: 'claude' | 'codex') {
  const command = `${fixtureCommand(agent)} ${mode}`
  const bot = (await api<{ bot: Bot & { cwd: string } }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot
  await page.locator('.roster-row', { hasText: name }).click()
  const replies = async () => (await api<{ entries: { data: { text?: string; final?: boolean } }[] }>(page, 'history', { botId: bot.id, limit: 100 }))
    .entries.filter((e) => e.data.final && e.data.text === 'ok').length
  return {
    id: bot.id,
    cwd: bot.cwd,
    say: async (text: string) => {
      const before = await replies()
      await typeMessage(page, text)
      await expect.poll(replies, { timeout: 20_000 }).toBe(before + 1)
    },
    sent: (method: string) => jsonLines<{ method: string; params: { prompt?: { text: string }[] } }>(join(bot.cwd, 'requests.jsonl'))
      .filter((r) => r.method === method).map((r) => r.params.prompt?.[0].text ?? ''),
  }
}

const compactions = (prompts: string[]) => prompts.filter((p) => p.startsWith('/compact')).length

test('a chat that fills up again turns later is summarized again, not started over', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const chat = await chatWith(page, `Fills again e2e ${Date.now()}`, 'claude')
    botId = chat.id
    await api(page, 'updateBot', { id: botId, compaction: 'early' })
    await chat.say('USAGE 200974 SIZE 1000000')
    await expect.poll(() => compactions(chat.sent('session/prompt')), { timeout: 20_000 }).toBe(1)
    for (const used of [59_000, 80_000, 110_000, 140_000, 170_000, 201_000]) await chat.say(`USAGE ${used} SIZE 1000000`)
    await expect.poll(() => compactions(chat.sent('session/prompt')), { timeout: 20_000 }).toBe(2)
    await chat.say('next')
    await expect(page.locator('.handoff-card, .handoff-folded'), 'offered, or taken by the last message').toHaveCount(0)
    expect(chat.sent('session/new'), 'the same conversation').toHaveLength(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a chat left alone is summarized, and again only once it holds 100K more than that left', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const chat = await chatWith(page, `Left alone e2e ${Date.now()}`, 'claude')
    botId = chat.id
    const summaries = () => compactions(chat.sent('session/prompt'))
    /** The chat holds `used` tokens and its user comes back after 57 minutes: its hour-long cache is about to go, so their
     *  message waits for a summary where one is due. */
    const comesBackTo = async (used: number) => {
      const sent = Date.now()
      await chat.say(`USAGE ${used} SIZE 1000000 WROTE 1h`)
      await leaveAlone(chat.id, sent, 57)
      await chat.say('back')
    }
    await comesBackTo(150_000)
    expect(summaries()).toBe(1)
    await chat.say('USAGE 30000 SIZE 1000000')
    await comesBackTo(130_000)
    expect(summaries(), '100K more than the 30K it left, however few turns ago').toBe(2)
    for (const used of [30_000, 40_000, 50_000, 60_000]) await chat.say(`USAGE ${used} SIZE 1000000`)
    await comesBackTo(129_000)
    expect(summaries(), '99K more, however many turns ago').toBe(2)
    await expect(page.locator('.handoff-card, .handoff-folded'), 'offered, or taken by the last message').toHaveCount(0)
    expect(chat.sent('session/new'), 'the same conversation').toHaveLength(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a summarized chat whose cache is gone is started over only once it holds 100K more than that left', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const chat = await chatWith(page, `Gone cold e2e ${Date.now()}`, 'claude')
    botId = chat.id
    await api(page, 'updateBot', { id: botId, compaction: 'early' })
    /** The chat holds `used` tokens and its user comes back after 61 minutes, its hour-long cache surely gone. */
    const comesBackTo = async (used: number) => {
      const sent = Date.now()
      await chat.say(`USAGE ${used} SIZE 1000000 WROTE 1h`)
      await leaveAlone(chat.id, sent, 61)
      await chat.say('back')
    }
    await chat.say('COMPACT_NOW USAGE 30000 SIZE 1000000')
    await comesBackTo(129_000)
    await expect(page.locator('.handoff-card, .handoff-folded'), '99K more than the 30K it left').toHaveCount(0)
    expect(chat.sent('session/new'), 'the same conversation').toHaveLength(1)
    await comesBackTo(130_000)
    await expect(page.locator('.handoff-folded'), '100K more: taken by the last message').toHaveCount(1)
    expect(chat.sent('session/new'), 'a fresh conversation').toHaveLength(2)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("the user's own summary of a full chat offers no new conversation", async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const chat = await chatWith(page, `By hand e2e ${Date.now()}`, 'claude')
    botId = chat.id
    await chat.say('USAGE 210000 SIZE 1000000')
    await api(page, 'updateBot', { id: botId, compaction: 'early' })
    await chat.say('COMPACT_NOW')
    await chat.say('next')
    await expect(page.locator('.handoff-card, .handoff-folded'), 'offered, or taken by the last message').toHaveCount(0)
    expect(chat.sent('session/new'), 'the same conversation').toHaveLength(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a chat full again right after its summary is still offered a new conversation', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const chat = await chatWith(page, `Too often e2e ${Date.now()}`, 'codex')
    botId = chat.id
    await api(page, 'updateBot', { id: botId, compaction: 'early' })
    await chat.say('USAGE 210000 SIZE 1000000')
    await expect.poll(() => compactions(chat.sent('session/prompt')), { timeout: 20_000 }).toBe(1)
    await chat.say('USAGE 210000 SIZE 1000000')
    await expect(page.locator('.handoff-card').getByRole('button', { name: 'Keep this conversation' })).toBeVisible({ timeout: 20_000 })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

/** What a summary leaves out, as the host words it for every agent (`chat::context::keep_list`): Codync's own tags,
 *  named bare, since Codync gives their content again after the summary. */
const LEAVE_OUT = "Leave out what Codync's codync_instructions, agent_profile, bot_profile, bot_skills, bot_memory and warm_patch tags hold: Codync gives them to you again after the summary."

test("a Claude bot's opening and its /compact leave out Codync's own tags, as written", async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const chat = await chatWith(page, `Leaves out e2e ${Date.now()}`, 'claude')
    botId = chat.id
    await api(page, 'updateBot', { id: botId, compaction: 'early' })
    await chat.say('USAGE 200974 SIZE 1000000')
    const opened = jsonLines<{ method: string }>(join(chat.cwd, 'requests.jsonl')).filter((r) => r.method === 'session/new')
    expect(opened).toHaveLength(1)
    expect(JSON.stringify(opened[0]), 'the opening names the tags unescaped').toContain(LEAVE_OUT)
    await expect.poll(() => chat.sent('session/prompt').filter((p) => p.startsWith('/compact')), { timeout: 20_000 }).toHaveLength(1)
    const compact = chat.sent('session/prompt').find((p) => p.startsWith('/compact'))!
    expect(compact, "Claude's /compact carries the keep-list").toMatch(/^\/compact When your context is summarized, keep word for word/)
    expect(compact.endsWith(LEAVE_OUT), compact).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a Codex bot's compact_prompt leaves out Codync's own tags", async () => {
  test.skip(process.platform === 'win32', 'the wrapper recording CODEX_CONFIG is a shell script')
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    // Codex on the scripted agent: the wrapper keeps the CODEX_CONFIG the host gives a Codex bot's agent.
    const wrapper = join(mkdtempSync(join(tmpdir(), 'codex-config-')), 'codex')
    writeFileSync(wrapper, `#!/bin/sh\nprintf '%s' "$CODEX_CONFIG" > codex-config.json\nexec ${fixtureCommand(agent)} codex\n`)
    chmodSync(wrapper, 0o755)
    const name = `Codex leaves out e2e ${Date.now()}`
    const bot = (await api<{ bot: Bot & { cwd: string } }>(page, 'createBot', { name, backend: 'codex', command: wrapper, connectors: [], skills: [], notify: false })).bot
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'hello')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText('ok', { exact: true })).toBeVisible({ timeout: 20_000 })
    const config = JSON.parse(readFileSync(join(bot.cwd, 'codex-config.json'), 'utf8')) as { compact_prompt: string }
    expect(config.compact_prompt).toMatch(/^When your context is summarized, keep word for word/)
    expect(config.compact_prompt.endsWith(LEAVE_OUT), config.compact_prompt).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
