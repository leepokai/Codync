import { test, expect, type Page } from '@playwright/test'
import { readFileSync, unlinkSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { chatWindowMinWidth } from '../src/shared/chat-layout.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, sandbox, setPref, setViewport, shoot, typeMessage, withPrefs } from './sandbox.ts'

type Entry = { id: string; turn: number; kind: string; data: { decision?: boolean; status?: string; selected?: string; from?: string; decisionId?: string } }

const fixture = resolve(__dirname, '../../../host/tests/fixtures/team_agent.py')
/** What a card says while its answer waits for the running turn to end. */
const WAITS = 'The bot reads it once this turn ends'

/** A bot on the scripted agent with its chat open; `--steer`: the agent takes a message into its running turn. */
async function openBot(page: Page, name: string, flags = '') {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: `${fixtureCommand(fixture)} ${flags}`, connectors: [], skills: [], notify: false,
  })
  await page.locator('.roster-row', { hasText: name }).click()
  return bot.id
}

async function cleanUp(page: Page, botId: string | undefined) {
  if (!botId) return
  await api(page, 'stop', { botId }).catch(() => {})
  await api(page, 'deleteBot', { botId }).catch(() => {})
}

/** The bot's folder: its agent logs what it is sent there, and a turn that asked with `ASK_HOLD` ends once `release` is. */
const folder = (botId: string) => join(sandbox().home, 'bots', botId, 'workspace')

/** The user's messages in the chat that say `text`. */
const messages = (page: Page, text: string) => page.locator('.transcript .message.user', { has: page.getByText(text, { exact: true }) })

test('choice buttons preserve numeric labels and show the same answer after a language switch', async ({}, testInfo) => {
  const { browser, page } = await attach()
  const previousLanguage = await page.evaluate(() => localStorage.getItem('appLanguage'))
  let botId: string | undefined
  try {
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('en')))
    await page.reload()
    const offline = page.getByRole('button', { name: 'Continue without an account', exact: false })
    await expect(page.locator('.nav-rail').or(offline).first()).toBeVisible()
    if (await offline.isVisible()) await offline.click()
    await expect(page.locator('.nav-rail')).toBeVisible()
    const command = fixtureCommand(fixture)
    const name = `Choice e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'ASK One\nTwo\nThree\nFour\nFifth line matters|2|4|4' })
    const card = page.locator('.decision-card').first()
    await expect(card.locator('.decision-card-question')).toContainText('One')
    await expect(card.locator('button.decision-option')).toHaveCount(2)
    await expect(card.getByPlaceholder('Something else')).toBeVisible()
    await expect(card).toContainText('Suggested')
    await card.getByRole('button', { name: 'Expand', exact: true }).click()
    await expect(card.locator('.decision-card-question')).not.toHaveClass(/line-clamp/)
    await expect(card).toContainText('Fifth line matters')
    await shoot(card, testInfo.outputPath('decision-en-pending-expanded.png'))
    await card.getByRole('button', { name: '2', exact: true }).click()
    await expect(card.locator('button.decision-option')).toHaveCount(0)
    await expect(page.locator('.transcript')).toContainText('Asked:')
    const history = await api<{ entries: Entry[] }>(page, 'history', { botId })
    const decision = history.entries.find((e) => e.data.decision)
    expect(decision?.data.status).toBe('answered')
    expect(decision?.data.selected).toBe('2')
    const replies = history.entries.filter((e) => e.kind === 'user' && e.data.from === 'decision')
    expect(replies).toHaveLength(1)
    // The card returns at once and stays open past its turn: the press is the user's next message, a turn of its own.
    expect(replies[0].turn).toBeGreaterThan(decision?.turn ?? Infinity)
    await api(page, 'send', { botId, text: `ASK Wait for the build?|Yes|${'x'.repeat(200)}` })
    const expiring = page.locator('.decision-card').last()
    await expect(expiring.locator('button.decision-option')).toHaveCount(2)
    // A 200-character option with no spaces wraps inside the card instead of widening it.
    expect(await expiring.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
    await api(page, 'stop', { botId })
    await expect(expiring.locator('button.decision-option')).toHaveCount(0)
    await expect(expiring).toContainText('No answer — the bot moved on')
    // The last row takes the user's own words: they answer the card and become the user's message.
    await api(page, 'send', { botId, text: 'ASK Which way?|Left|Right' })
    const own = page.locator('.decision-card').last()
    await expect(own.locator('button.decision-option')).toHaveCount(2)
    await own.getByPlaceholder('Something else').fill('Neither, go up')
    await page.keyboard.press('Enter')
    await expect(own.locator('button.decision-option')).toHaveCount(0)
    await expect(own).toContainText('Neither, go up')
    const after = await api<{ entries: Entry[] }>(page, 'history', { botId })
    const ownCard = after.entries.filter((e) => e.data.decision).at(-1)
    expect(ownCard?.data.status).toBe('answered')
    expect(ownCard?.data.selected).toBe('Neither, go up')
    // Own words stay the user's ordinary message (the bot's call already returned), marked as the card's answer.
    const ownWords = after.entries.filter((e) => e.kind === 'user' && e.data.decisionId === ownCard?.id)
    expect(ownWords.map((e) => e.data.from)).toEqual([undefined])
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('zh')))
    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()
    await expect(card).toContainText('2')
    await expect(page.locator('.decision-card').nth(1)).toContainText('没有回答，机器人已继续')
    await expect(card.locator('button.decision-option')).toHaveCount(0)
    await shoot(card, testInfo.outputPath('decision-zh-answered.png'))
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await page.evaluate((previous) => {
      if (previous === null) localStorage.removeItem('appLanguage')
      else localStorage.setItem('appLanguage', previous)
    }, previousLanguage)
    await page.reload()
    await browser.close()
  }
})

test('an option pressed while the bot works waits on its card, not in the queue, until the turn ends or Send now', async ({}, testInfo) => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Choice waits e2e ${Date.now()}`)
    const card = page.locator('.decision-card').last()
    const waits = card.getByText(WAITS, { exact: true })
    const queued = page.locator('.queued-row')
    const replies = page.locator('.transcript .message.agent', { hasText: 'reply:' })

    // The turn that asked holds, and this agent takes nothing into it.
    const release = join(folder(botId), 'release')
    await api(page, 'send', { botId, text: 'ASK_HOLD Which way?|Left|Right' })
    await card.getByRole('button', { name: 'Left', exact: true }).click()
    await expect(card.locator('.decision-outcome')).toHaveText('Left')
    await expect(waits).toBeVisible()
    // What the user sends after it is all the queue holds, and the chat has no message of the option yet.
    await typeMessage(page, 'and the docs')
    await expect(queued).toHaveCount(1)
    await expect(queued).toContainText('and the docs')
    await expect(messages(page, 'Left')).toHaveCount(0)
    await shoot(card, testInfo.outputPath('decision-answer-waits.png'))

    // The turn ends by itself: the bot reads what waited in one turn, the option first.
    writeFileSync(release, '')
    await expect(replies).toHaveCount(1)
    expect(readFileSync(join(folder(botId), 'prompts.jsonl'), 'utf8').trim().split('\n').at(-1)).toMatch(/Left.*and the docs/)
    await expect(messages(page, 'Left')).toHaveCount(1)
    await expect(waits).toHaveCount(0)

    // Send now on the card stops the turn for the answer.
    unlinkSync(release)
    await api(page, 'send', { botId, text: 'ASK_HOLD Which colour?|Red|Blue' })
    await card.getByRole('button', { name: 'Red', exact: true }).click()
    await expect(waits).toBeVisible()
    await card.getByRole('button', { name: 'Send now', exact: true }).click()
    await expect(replies).toHaveCount(2)
    await expect(messages(page, 'Red')).toHaveCount(1)
    await expect(waits).toHaveCount(0)
    await expect(card.getByRole('button', { name: 'Send now', exact: true })).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('an option pressed while the bot works is heard in the running turn of an agent that takes messages mid-turn', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Choice joins e2e ${Date.now()}`, '--steer')
    const card = page.locator('.decision-card').last()
    await api(page, 'send', { botId, text: 'ASK_HOLD Which way?|Left|Right' })
    await card.getByRole('button', { name: 'Left', exact: true }).click()
    // The turn that asked still holds, and the option is a message of it already: nothing waits.
    await expect(messages(page, 'Left')).toHaveCount(1)
    await expect(card.locator('.decision-outcome')).toHaveText('Left')
    await expect(card).not.toContainText(WAITS)
    await expect(page.locator('.queued-row')).toHaveCount(0)
    writeFileSync(join(folder(botId), 'release'), '')
    await expect(page.locator('.transcript .message.agent', { hasText: 'Heard: ' })).toContainText('Left')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('an answer taken back before the bot read it asks again on its card, and one a Stop drops expires it', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Choice back e2e ${Date.now()}`)
    const card = page.locator('.decision-card').last()
    const left = card.getByRole('button', { name: 'Left', exact: true })
    await api(page, 'send', { botId, text: 'ASK_HOLD Which way?|Left|Right' })
    await expect(left).toBeVisible()
    // Typed, the answer is a message of the user's own: the queue has it too, with Remove.
    await typeMessage(page, 'Neither, go up')
    await expect(card.locator('.decision-outcome')).toHaveText('Neither, go up')
    await expect(card).toContainText(WAITS)
    await page.locator('.queued-row').getByRole('button', { name: 'Remove', exact: true }).click()
    await expect(left).toBeVisible()
    await expect(card).not.toContainText(WAITS)

    await left.click()
    await expect(card).toContainText(WAITS)
    await api(page, 'stop', { botId })
    await expect(card.locator('.decision-outcome')).toHaveText('No answer — the bot moved on')
    await expect(card).not.toContainText(WAITS)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a choice and an approval are equally wide, wider with larger text, and never wider than the chat', async ({}, testInfo) => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const restore = await withPrefs(page, { conversationFontSize: 12 })
  let botId: string | undefined
  try {
    await setViewport(cdp, 1500, 800)
    botId = await openBot(page, `Card width e2e ${Date.now()}`)
    // Both cards at once: the turn asks for a permission, then the user.
    await api(page, 'send', { botId, text: 'ASK_PERMISSION Which way?|Left|Right' })
    const cards = page.locator('.transcript .permission-card')
    await expect(cards).toHaveCount(2)
    const widths = () => cards.evaluateAll((all) => all.map((card) => Math.round(card.getBoundingClientRect().width)))
    await expect.poll(widths, 'at the default text size').toEqual([560, 560])
    await shoot(cards.last(), testInfo.outputPath('decision-default-text.png'))
    await setPref(page, 'conversationFontSize', 18)
    await expect.poll(widths, 'at the largest text size').toEqual([840, 840])

    await setViewport(cdp, chatWindowMinWidth, 800)
    const chat = await page.locator('.transcript').evaluate((el) => ({ width: el.clientWidth, wider: el.scrollWidth > el.clientWidth }))
    expect(chat.wider, 'the narrowest chat scrolls sideways').toBe(false)
    for (const width of await widths()) expect(width).toBeLessThan(chat.width)
    await page.screenshot({ path: testInfo.outputPath('cards-narrow-chat.png') })
  } finally {
    await cleanUp(page, botId)
    await restore()
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
