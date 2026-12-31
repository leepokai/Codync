import { test, expect, type Locator, type Page } from '@playwright/test'
import { readFileSync, renameSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agent as relayAgent } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, hostBinary, NO_STAND_INS, rosterRow, typeMessage } from './sandbox.ts'

// Begins a turn by itself when the file `wake` appears in its folder, saying what the file says.
const agent = resolve(__dirname, '../../../host/tests/fixtures/own_turn_agent.py')
// A Codex that goes on by itself after a message that says `goal`, driven by Codync's own adapter.
const codex = resolve(__dirname, '../../../host/crates/agent/tests/fixtures/codex_shell.py')

type Bot = { id: string; cwd: string; status: string }

/** Has the agent begin a turn that says `said`, written whole before the agent can read it. */
function wake(bot: Bot, said: string) {
  writeFileSync(join(bot.cwd, 'waking'), said)
  renameSync(join(bot.cwd, 'waking'), join(bot.cwd, 'wake'))
}

/** How many turns the agent began by itself. */
const begun = (bot: Bot) => readFileSync(join(bot.cwd, 'calls.jsonl'), 'utf8').split('"began"').length - 1

const status = async (page: Page, id: string) => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot.status

test('a turn the agent begins by itself shows in the chat, holds a new message, and Stop ends it', async () => {
  const { browser, page } = await attach()
  const name = `Own turn e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await rosterRow(page, name).click()
    const replies = page.locator('.transcript .message.agent')
    const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })

    await typeMessage(page, 'run it in the background')
    await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(1)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    wake(bot, 'The tests passed.')
    await expect(replies.filter({ hasText: 'The tests passed.' })).toBeVisible()
    await test.info().attach('its reply shows', { body: await page.screenshot(), contentType: 'image/png' })
    await expect.poll(() => status(page, bot.id)).toBe('idle')

    await typeMessage(page, 'once more')
    await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(2)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await expect(stop).toHaveCount(0)
    wake(bot, 'slow')
    await expect.poll(() => status(page, bot.id)).toBe('working')
    await expect(stop).toBeVisible()
    await test.info().attach('its own turn runs', { body: await page.screenshot(), contentType: 'image/png' })
    // Sent meanwhile, it waits for the turn to end.
    await typeMessage(page, 'still there?')
    await expect(page.locator('.queued-row').filter({ hasText: 'still there?' })).toBeVisible()
    await page.locator('.queued-row').getByRole('button', { name: 'Remove' }).click()
    await stop.click()
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await expect(stop).toHaveCount(0)

    await typeMessage(page, 'and now?')
    await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(3)
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

/** Walks a new bot's open chat, whose agent goes on by itself towards a goal, and deletes the bot. */
async function inGoalChat(
  label: string,
  runs: { command: string; mode?: string },
  walk: (chat: { page: Page; bot: Bot; row: Locator }) => Promise<void>,
) {
  const { browser, page } = await attach()
  const name = `Goal e2e ${label} ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: 'custom', connectors: [], skills: [], notify: false, ...runs,
    })
    botId = bot.id
    const row = rosterRow(page, name)
    await row.click()
    await walk({ page, bot, row })
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
}

// Each way an agent tells of the turns it goes on with towards a goal (own_turn_agent.py); Kilo tells nothing.
for (const tells of ['codync', 'qwen', 'opencode', 'kilo']) {
  test(`what an agent goes on with by itself asks on a card, shows as working and stops for good: ${tells}`, async () => {
    await inGoalChat(tells, { command: `${fixtureCommand(agent)} ${tells}`, mode: 'ask' }, async ({ page, bot, row }) => {
      const replies = page.locator('.transcript .message.agent')
      const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })

      await typeMessage(page, 'go')
      await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(1)
      await expect.poll(() => status(page, bot.id)).toBe('idle')
      wake(bot, 'ask')
      const card = page.locator('.permission-card')
      await expect(card).toContainText('echo step')
      await expect(row).toContainText('Needs approval')
      await test.info().attach('its card waits', { body: await page.screenshot(), contentType: 'image/png' })
      await card.getByRole('button', { name: 'Allow', exact: true }).click()
      // Kilo doesn't tell that its turn ended: its reply shows once it was quiet for 15 s.
      await expect(replies.filter({ hasText: 'Answered: yes' })).toBeVisible({ timeout: 30_000 })

      await typeMessage(page, 'go on')
      await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(2)
      await expect.poll(() => status(page, bot.id)).toBe('idle')
      const before = begun(bot)
      wake(bot, 'goal')
      await expect.poll(() => begun(bot)).toBeGreaterThan(before + 3)
      expect(await status(page, bot.id)).toBe('working')
      await expect(stop).toBeVisible()
      await test.info().attach('it goes on by itself', { body: await page.screenshot(), contentType: 'image/png' })
      await stop.click()
      await expect.poll(() => status(page, bot.id)).toBe('idle')
      await expect(stop).toHaveCount(0)
      const stopped = begun(bot)
      await test.info().attach('stopped', { body: await page.screenshot(), contentType: 'image/png' })

      await typeMessage(page, 'still there?')
      await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(3)
      await expect.poll(() => status(page, bot.id)).toBe('idle')
      expect(begun(bot)).toBe(stopped)
    })
  })
}

// Told as Codync's own adapters and as Qwen Code do: the next turn begins as the last one ends, or as the agent answers.
for (const tells of ['codync', 'qwen']) {
  test(`what an agent begins right behind its answer is a reply of its own: ${tells}`, async () => {
    await inGoalChat(`behind ${tells}`, { command: `${fixtureCommand(agent)} ${tells}` }, async ({ page, bot }) => {
      const replies = page.locator('.transcript .message.agent')
      await typeMessage(page, 'in one write: The build passed. | The tests passed.')
      await expect(replies).toContainText(['Started.', 'The build passed.', 'The tests passed.'])
      await expect(replies).toHaveCount(3)
      await expect.poll(() => status(page, bot.id)).toBe('idle')
      await test.info().attach('three replies', { body: await page.screenshot(), contentType: 'image/png' })
    })
  })
}

// DeepSeek Harness (`dsh`) tells of no round: it works on from its first reply on, and nothing says where its answer ends.
for (const tells of ['codync', 'qwen', 'dsh']) {
  test(`a message sent while an agent works towards a goal is answered at its next pause: ${tells}`, async () => {
    await inGoalChat(`asked ${tells}`, { command: `${fixtureCommand(agent)} ${tells}` }, async ({ page, bot }) => {
      const replies = page.locator('.transcript .message.agent')
      const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })
      await typeMessage(page, 'go')
      await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(1)
      if (tells !== 'dsh') await expect.poll(() => status(page, bot.id)).toBe('idle')
      wake(bot, 'goal')
      await expect.poll(() => begun(bot)).toBeGreaterThan(1)
      await expect.poll(() => status(page, bot.id)).toBe('working')

      await typeMessage(page, 'and now?')
      // The steps up to the message are one reply, and its answer ends the next: what the agent goes on with is in neither.
      const answer = tells === 'dsh' ? /Started\./ : /^step \d+.*Started\.$/s
      await expect(replies).toHaveText([/^Started\.$/, /^step 1(?!\d)/, answer])
      await expect(page.locator('.queued-row')).toHaveCount(0)
      const answered = begun(bot)
      await expect.poll(() => begun(bot)).toBeGreaterThan(answered + 3)
      await expect.poll(() => status(page, bot.id)).toBe('working')
      await test.info().attach('answered, and it goes on', { body: await page.screenshot(), contentType: 'image/png' })
      await stop.click()
      await expect(page.locator('.transcript').getByText('Stopped.', { exact: true })).toHaveCount(1)
      await expect.poll(() => status(page, bot.id)).toBe('idle')
      await expect(stop).toHaveCount(0)
      await expect(replies).toHaveCount(3)
      await test.info().attach('stopped', { body: await page.screenshot(), contentType: 'image/png' })
    })
  })
}

// The app has no Stop while the bot is idle: one pressed as a round ends reaches the host between two, where nothing runs.
test('one Stop between two rounds ends what an agent goes on with by itself, until the next message', async () => {
  await inGoalChat('between', { command: fixtureCommand(agent) }, async ({ page, bot }) => {
    const replies = page.locator('.transcript .message.agent')
    const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })
    const said = page.locator('.transcript').getByText('Stopped.', { exact: true })
    await typeMessage(page, 'go')
    await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(1)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await api(page, 'stop', { botId: bot.id })
    wake(bot, 'goal')
    // The round that begins all the same is stopped, and the chat says so.
    await expect(said).toHaveCount(1)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await expect(stop).toHaveCount(0)
    const stopped = begun(bot)
    await test.info().attach('stopped as it goes on', { body: await page.screenshot(), contentType: 'image/png' })

    await typeMessage(page, 'still there?')
    await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(2)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    expect(begun(bot)).toBe(stopped)

    // The message ended that Stop: what the agent goes on with after it runs until the next one.
    wake(bot, 'goal')
    await expect.poll(() => begun(bot)).toBeGreaterThan(stopped + 3)
    await stop.click()
    await expect(said).toHaveCount(2)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await expect(stop).toHaveCount(0)
  })
})

// An agent that only says it took a goal on thinks in silence before its next round.
test('an agent that thinks before it goes on reads as working, and Stop ends it', async () => {
  await inGoalChat('silent', { command: `${fixtureCommand(agent)} dsh` }, async ({ page, bot }) => {
    const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })
    await typeMessage(page, 'go on until it is done')
    await expect(page.locator('.transcript .message.agent').filter({ hasText: 'Started.' })).toHaveCount(1)
    await expect.poll(() => status(page, bot.id)).toBe('working')
    await expect(stop).toBeVisible()
    await test.info().attach('it thinks', { body: await page.screenshot(), contentType: 'image/png' })
    await stop.click()
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await expect(stop).toHaveCount(0)
  })
})

test('a refused card ends the turn of an agent that says nothing more', async () => {
  await inGoalChat('refused', { command: `${fixtureCommand(agent)} kilo`, mode: 'ask' }, async ({ page, bot }) => {
    await typeMessage(page, 'go')
    await expect(page.locator('.transcript .message.agent').filter({ hasText: 'Started.' })).toHaveCount(1)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    wake(bot, 'ask first')
    await page.locator('.permission-card').getByRole('button', { name: 'Deny' }).click()
    await expect(page.locator('.request-line').last()).toContainText('Denied')
    await expect.poll(() => status(page, bot.id), { timeout: 30_000 }).toBe('idle')
    await test.info().attach('refused', { body: await page.screenshot(), contentType: 'image/png' })
  })
})

// Kilo doesn't tell that its turn ended: a message that waits goes once it was quiet for a moment.
test('a message sent while the agent says something by itself goes after its last words', async () => {
  await inGoalChat('talk', { command: `${fixtureCommand(agent)} kilo` }, async ({ page, bot }) => {
    const replies = page.locator('.transcript .message.agent')
    await typeMessage(page, 'go')
    await expect(replies.filter({ hasText: 'Started.' })).toHaveCount(1)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    wake(bot, 'talk')
    await expect.poll(() => status(page, bot.id)).toBe('working')
    await typeMessage(page, 'and now?')
    await expect(page.locator('.queued-row').filter({ hasText: 'and now?' })).toBeVisible()
    await test.info().attach('it waits', { body: await page.screenshot(), contentType: 'image/png' })
    await expect(replies).toContainText(['Started.', 'word 1 word 2 word 3 word 4 word 5 word 6 word 7 word 8', 'Started.'], { timeout: 30_000 })
    await expect(replies).toHaveCount(3)
    await expect(page.locator('.queued-row')).toHaveCount(0)
    await test.info().attach('it went after the last words', { body: await page.screenshot(), contentType: 'image/png' })
  })
})

// Codex begins them right behind the answer of the message before, which stays a reply of its own.
test("Codex's turns towards a goal come after the answer before them, and Stop ends the one that runs", async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  await inGoalChat('codex', { command: `'${hostBinary()}' agent-native codex '${codex}'` }, async ({ page, bot, row }) => {
    const replies = page.locator('.transcript .message.agent')
    const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })
    await api(page, 'send', { botId: bot.id, text: 'goal 2' })
    await expect(replies).toHaveCount(2)
    await expect(replies).toContainText(['ok', 'step 2'])
    await expect.poll(() => status(page, bot.id)).toBe('idle')

    await api(page, 'send', { botId: bot.id, text: 'goal serve' })
    await expect(replies.filter({ hasText: 'ok' })).toHaveCount(2)
    // The command its own turn runs.
    await expect(row).toContainText('serve')
    expect(await status(page, bot.id)).toBe('working')
    await expect(stop).toBeVisible()
    await test.info().attach('it goes on by itself', { body: await page.screenshot(), contentType: 'image/png' })
    await stop.click()
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await expect(stop).toHaveCount(0)
    await expect(page.locator('.transcript')).toContainText('Stopped.')
    await test.info().attach('stopped', { body: await page.screenshot(), contentType: 'image/png' })

    await api(page, 'send', { botId: bot.id, text: 'still there?' })
    await expect(replies.filter({ hasText: 'ok' })).toHaveCount(3)
    await expect.poll(() => status(page, bot.id)).toBe('idle')
  })
})

test('out of usage, a turn the agent began by itself goes on with the fallback in the chat', async () => {
  const { browser, page } = await attach()
  const name = `Own turn fallback e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      // A command of this run's own: the last run's rests until its limit resets.
      name, backend: 'custom', command: `${fixtureCommand(agent)} ${Date.now()}`, connectors: [], skills: [], notify: false,
      fallbacks: [{ backend: 'codex', command: relayAgent('standin'), model: null, modelOptions: {} }],
    })
    botId = bot.id
    await rosterRow(page, name).click()
    const chat = page.getByRole('log', { name: 'Messages' })

    await typeMessage(page, 'run it in the background')
    await expect(chat.getByText('Started.')).toBeVisible()
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    wake(bot, 'limit')
    await expect(chat.locator('.switch-divider').filter({ hasText: /Codex.*Usage limit/i })).toBeVisible({ timeout: 30_000 })
    await expect(chat.getByText('standin answered')).toBeVisible({ timeout: 30_000 })
    await expect.poll(() => status(page, bot.id)).toBe('idle')
    await test.info().attach('the fallback answers', { body: await page.screenshot(), contentType: 'image/png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
