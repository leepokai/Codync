import { test, expect } from '@playwright/test'
import { readFileSync, unlinkSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, sandbox, shoot, typeMessage } from './sandbox.ts'

type Entry = { id: string; turn: number; kind: string; data: { decision?: boolean; status?: string; selected?: string; from?: string; decisionId?: string } }

const fixture = resolve(__dirname, '../../../host/tests/fixtures/team_agent.py')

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
    const name = `Choice waits e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(fixture), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const card = page.locator('.decision-card').last()
    const waits = card.getByText('The bot reads it once this turn ends', { exact: true })
    const queued = page.locator('.queued-row')
    const replies = page.locator('.transcript .message.agent', { hasText: 'reply:' })
    const answers = (option: string) => page.locator('.transcript .message.user', { has: page.getByText(option, { exact: true }) })

    // The turn that asked holds until `release` is there, and this agent takes nothing into it.
    const workspace = join(sandbox().home, 'bots', botId, 'workspace')
    const release = join(workspace, 'release')
    await api(page, 'send', { botId, text: 'ASK_HOLD Which way?|Left|Right' })
    await card.getByRole('button', { name: 'Left', exact: true }).click()
    await expect(card.locator('.decision-outcome')).toHaveText('Left')
    await expect(waits).toBeVisible()
    // What the user sends after it is all the queue holds, and the chat has no message of the option yet.
    await typeMessage(page, 'and the docs')
    await expect(queued).toHaveCount(1)
    await expect(queued).toContainText('and the docs')
    await expect(answers('Left')).toHaveCount(0)
    await shoot(card, testInfo.outputPath('decision-answer-waits.png'))

    // The turn ends by itself: the bot reads what waited in one turn, the option first.
    writeFileSync(release, '')
    await expect(replies).toHaveCount(1)
    expect(readFileSync(join(workspace, 'prompts.jsonl'), 'utf8').trim().split('\n').at(-1)).toMatch(/Left.*and the docs/)
    await expect(answers('Left')).toHaveCount(1)
    await expect(waits).toHaveCount(0)

    // Send now on the card stops the turn for the answer.
    unlinkSync(release)
    await api(page, 'send', { botId, text: 'ASK_HOLD Which colour?|Red|Blue' })
    await card.getByRole('button', { name: 'Red', exact: true }).click()
    await expect(waits).toBeVisible()
    await card.getByRole('button', { name: 'Send now', exact: true }).click()
    await expect(replies).toHaveCount(2)
    await expect(answers('Red')).toHaveCount(1)
    await expect(waits).toHaveCount(0)
    await expect(card.getByRole('button', { name: 'Send now', exact: true })).toHaveCount(0)
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
