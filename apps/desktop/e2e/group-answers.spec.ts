import { test, expect, type Locator, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, typeMessage } from './sandbox.ts'

// Who answers in a group and on a page of three (docs/features/groups-and-replies.md#who-answers). Each bot follows the
// rules the test writes in its folder (`script.json` of host/tests/fixtures/team_agent.py); one with `hold` is at work until
// the test writes `release` there.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')

type Rule = { when: string; say?: string; hold?: boolean; calls?: [string, string, object][] }
type Bot = { id: string; name: string; cwd: string }

/** Three bots and, unless `apart`, their group with its chat open. All of it is gone once `run` is over. */
async function crew(run: (page: Page, group: string, bots: Bot[]) => Promise<void>, { apart = false } = {}) {
  const { browser, page } = await attach()
  const stamp = String(Date.now()).slice(-6)
  const bots: Bot[] = []
  let group = ''
  try {
    for (const name of ['Ada', 'Bo', 'Cy']) {
      const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
        name: `${name}${stamp}`, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
      })
      bots.push(bot)
    }
    if (!apart) {
      const made = await api<{ bot: { id: string } }>(page, 'createBot', { name: `Crew ${stamp}`, kind: 'group', members: bots.map((b) => b.id) })
      group = made.bot.id
      await page.locator('.roster-row', { hasText: `Crew ${stamp}` }).click()
    }
    await run(page, group, bots)
  } finally {
    for (const bot of bots) release(bot)
    for (const botId of [...(group ? [group] : []), ...bots.map((b) => b.id)]) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
}

const follows = (bot: Bot, rules: Rule[]) => writeFileSync(join(bot.cwd, 'script.json'), JSON.stringify(rules))
const release = (bot: Bot) => writeFileSync(join(bot.cwd, 'release'), '')
const chatOf = (page: Page) => page.locator('main').first()
const says = (chat: Locator, text: string) => chat.locator('.message.agent', { hasText: text })
const answering = (chat: Locator, bot: Bot) => chat.locator('.answering-row', { hasText: bot.name })
const picture = (page: Page, name: string) => page.screenshot({ path: test.info().outputPath(`${name}.png`), animations: 'disabled' })

test('nobody tagged, the first in the list passes and the next one answers; once all pass, one quiet line says so', async () => {
  await crew(async (page, _group, [ada, bo, cy]) => {
    follows(ada, [{ when: 'Friday or Monday?' }, { when: 'Anything else?' }])
    follows(bo, [{ when: 'Friday or Monday?', say: 'Monday.' }, { when: 'Anything else?' }])
    follows(cy, [{ when: 'Anything else?' }])
    const chat = chatOf(page)
    await typeMessage(page, 'Friday or Monday?')
    await expect(says(chat, 'Monday.')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.answering-row')).toHaveCount(0)
    await expect(chat.locator('.message.agent')).toHaveCount(1)

    await typeMessage(page, 'Anything else?')
    await expect(chat.getByText('Nobody had anything to add.')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.message.agent')).toHaveCount(1)
    await picture(page, 'nobody-to-add')
  })
})

test('those tagged answer at once, each in a line of its own, and the one tagged last sums up; Stop ends all of them', async () => {
  await crew(async (page, _group, [ada, bo, cy]) => {
    const both = 'Ship on Friday?'
    follows(ada, [{ when: 'First try', hold: true, say: 'Too late.' }, { when: both, hold: true, say: 'Yes, the tests pass.' }])
    follows(bo, [{ when: 'First try', hold: true, say: 'Too late.' }, { when: both, hold: true, say: 'No, nobody is around.' }])
    follows(cy, [{ when: 'Yes, the tests pass.', say: 'Wait for Monday.' }])
    const chat = chatOf(page)
    const tags = `@${ada.name} @${bo.name} @${cy.name}`

    await typeMessage(page, `${tags} First try`)
    await expect(answering(chat, ada).locator('.working')).toBeVisible({ timeout: 30_000 })
    await expect(answering(chat, bo).locator('.working')).toBeVisible()
    await expect(answering(chat, cy)).toContainText('Sums up at the end')
    await picture(page, 'answering')
    await page.getByRole('button', { name: 'Stop', exact: true }).first().click()
    await expect(chat.locator('.answering-row')).toHaveCount(0, { timeout: 30_000 })
    await expect(chat.locator('.message.agent')).toHaveCount(0)

    await typeMessage(page, `${tags} ${both}`)
    await expect(answering(chat, bo).locator('.working')).toBeVisible({ timeout: 30_000 })
    release(ada)
    // The first answer shows while the other still works, and the last one goes on waiting.
    await expect(says(chat, 'Yes, the tests pass.')).toBeVisible({ timeout: 30_000 })
    await expect(answering(chat, ada)).toHaveCount(0)
    await expect(answering(chat, cy)).toContainText('Sums up at the end')
    release(bo)
    await expect(says(chat, 'Wait for Monday.')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.message.agent')).toHaveCount(3)
    await expect(chat.locator('.answering-row')).toHaveCount(0)
    await picture(page, 'summed-up')
  })
})

test('a bot asks two at once: one capsule names both with how each stands, and opens the page of the three', async () => {
  await crew(async (page, _group, [ada, bo, cy]) => {
    const to = `bot:${bo.id},bot:${cy.id}`
    follows(ada, [
      { when: 'Ask the others', calls: [['chat', 'send_message', { to, text: 'What is left?' }]], say: 'I asked both.' },
      { when: 'The tests.', say: 'Both are at it.' },
    ])
    follows(bo, [{ when: 'What is left?', say: 'The tests.' }])
    follows(cy, [{ when: 'What is left?', hold: true, say: 'The notes.' }])
    await page.locator('.roster-row', { hasText: ada.name }).click()
    const chat = chatOf(page)
    await typeMessage(page, 'Ask the others')
    const capsule = chat.locator('.transcript .conversation-capsule')
    await expect(capsule).toHaveCount(1, { timeout: 30_000 })
    const side = (bot: Bot) => capsule.locator('.capsule-side', { hasText: bot.name }).locator('.answer-mark')
    await expect(side(bo)).toHaveAttribute('aria-label', 'Answered', { timeout: 30_000 })
    await expect(side(cy)).toHaveAttribute('aria-label', 'Waiting')

    await capsule.click()
    const panel = page.locator('.details-panel .side-chat')
    for (const { name } of [ada, bo, cy]) await expect(panel.locator('.conversation-header')).toContainText(name)
    // Beside the asker's name stands whom it asks, and what still works has a line of its own.
    await expect(panel.locator('.conversation-speaker').first().locator('.asked-side')).toHaveText([bo.name, cy.name])
    await expect(answering(panel, cy).locator('.working')).toBeVisible()
    await picture(page, 'asked-two')
    release(cy)
    await expect(says(panel, 'The notes.')).toBeVisible({ timeout: 30_000 })
    await expect(side(cy)).toHaveAttribute('aria-label', 'Answered')
  }, { apart: true })
})
