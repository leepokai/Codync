import { test, expect, type Locator, type Page } from '@playwright/test'
import { unlinkSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { agent } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, jsonLines, openDetails, rosterRow, sandbox, taskRow, typeMessage, workAgent } from './sandbox.ts'

// The user signs in to a bot's own agent while its fallback works on the turn. When the fallback stops too, the turn goes
// back to the agent they signed in to: no second sign-in is asked for and nothing waits for the fallback's limit
// (docs/features/agent-fallback/agent-that-came-back.md).

const file = (botId: string, name: string) => join(sandbox().home, 'bots', botId, 'workspace', name)

/** The scripted agent `command` starts, as one of this test's own (its last argument): an agent that stopped rests for
 * every bot on it, so one an earlier test signed out wouldn't get the turn at all. */
const own = (command: string) => `${command} ${Date.now()}`

/** A Kimi Code bot on the scripted agent `command` starts: host/tests/fixtures/relay_agent.py, unless told otherwise,
 * which answers "primary answered". */
async function kimiBot(page: Page, name: string, made: string[], command = agent('primary')) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'kimi', command: own(command), connectors: [], skills: [], notify: false,
  })
  made.push(bot.id)
  return bot.id
}

/** Gives the bot a Codex fallback that holds its prompt, and stops as its flag file `stops` says once it goes on
 * (`letGo`). `then`: the scripted agent that is next in line. */
async function heldFallback(page: Page, botId: string, stops: 'limit' | 'signedout', then?: string) {
  for (const flag of ['held', stops]) writeFileSync(file(botId, `standin.${flag}`), '')
  const on = (backend: string, name: string) => ({ backend, command: own(agent(name)), model: null, modelOptions: {} })
  const fallbacks = [on('codex', 'standin'), ...(then ? [on('custom', then)] : [])]
  await api(page, 'updateBot', { id: botId, fallbacks })
}

/** Waits until the bot's fallback works on the turn, which its own agent, signed out, couldn't answer. */
async function fallbackWorks(botId: string) {
  const prompts = () => jsonLines(file(botId, 'standin.jsonl')).filter((r) => r.method === 'session/prompt').length
  await expect.poll(prompts, { timeout: 30_000 }).toBe(1)
}

const letGo = (botId: string) => unlinkSync(file(botId, 'standin.held'))

/** Kimi Code is signed in: a turn of it that ends well says so, here another bot's. */
async function signIn(page: Page, made: string[]) {
  const botId = await kimiBot(page, `Signed in e2e ${Date.now()}`, made)
  await api(page, 'send', { botId, text: 'hello' })
}

/** `transcript` tells the turn's way there and back, and nothing in it waits for the limit. */
async function wentBack(transcript: Locator) {
  const moves = transcript.locator('.switch-divider')
  await expect(moves).toHaveText([/Kimi Code.*Codex.*Signed out/, /Codex.*Kimi Code.*Switched back/], { timeout: 30_000 })
  await expect(transcript.getByText(/^Will resend at /)).toHaveCount(0)
}

async function cleanUp(page: Page, made: string[]) {
  for (const botId of made) {
    await api(page, 'stopWork', { botId }).catch(() => {})
    await api(page, 'deleteBot', { botId }).catch(() => {})
  }
}

for (const { stops, why } of [{ stops: 'limit', why: 'is out of usage' }, { stops: 'signedout', why: 'is signed out too' }] as const) {
  test(`a message goes back to the agent signed in to while its fallback worked, when that one ${why}`, async () => {
    test.setTimeout(120_000)
    const { browser, page } = await attach()
    const name = `Came back e2e ${Date.now()}`
    const made: string[] = []
    try {
      const botId = await kimiBot(page, name, made)
      writeFileSync(file(botId, 'primary.signedout'), '')
      await heldFallback(page, botId, stops)
      await rosterRow(page, name).click()
      await typeMessage(page, 'Fix the build')
      await fallbackWorks(botId)
      const chat = page.getByRole('log', { name: 'Messages' })
      const card = chat.locator('.request-card', { hasText: 'Kimi Code' })
      await expect(card.getByRole('button', { name: 'Sign in' })).toBeVisible()
      await page.screenshot({ path: `test-results/fallback-came-back-${stops}-works.png` })

      unlinkSync(file(botId, 'primary.signedout'))
      await signIn(page, made)
      await expect(card).toContainText('Signed in', { timeout: 30_000 })
      letGo(botId)

      await expect(chat.getByText('primary answered')).toBeVisible({ timeout: 30_000 })
      await wentBack(chat)
      await expect(card).toHaveCount(1)
      await expect(card).toContainText('Signed in')
      await page.screenshot({ path: `test-results/fallback-came-back-${stops}.png` })
    } finally {
      await cleanUp(page, made)
      await browser.close()
    }
  })
}

test('an agent that is still signed out when the message goes back to it asks again, though another one answers', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Asks again e2e ${Date.now()}`
  const made: string[] = []
  try {
    const botId = await kimiBot(page, name, made)
    writeFileSync(file(botId, 'primary.signedout'), '')
    await heldFallback(page, botId, 'limit', 'spare')
    await rosterRow(page, name).click()
    await typeMessage(page, 'Fix the build')
    await fallbackWorks(botId)
    const chat = page.getByRole('log', { name: 'Messages' })
    const cards = chat.locator('.request-card', { hasText: 'Kimi Code' })
    await signIn(page, made)
    await expect(cards).toContainText('Signed in', { timeout: 30_000 })
    letGo(botId)

    await expect(chat.getByText('spare answered')).toBeVisible({ timeout: 30_000 })
    await expect(cards).toHaveCount(2)
    await expect(cards.first()).toContainText('Signed in')
    await expect(cards.last().getByRole('button', { name: 'Sign in' })).toBeVisible()
    await page.screenshot({ path: 'test-results/fallback-came-back-asks-again.png' })
  } finally {
    await cleanUp(page, made)
    await browser.close()
  }
})

test("a thread's task goes back to the agent signed in to while its fallback worked, and is done", async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Thread came back e2e ${Date.now()}`
  const made: string[] = []
  try {
    const botId = await kimiBot(page, name, made, fixtureCommand(workAgent))
    writeFileSync(file(botId, 'thread-signedout'), '')
    await heldFallback(page, botId, 'limit')
    await rosterRow(page, name).click()
    await typeMessage(page, 'ADD Log in|anything')
    await fallbackWorks(botId)
    const card = page.locator('.transcript .request-card', { hasText: 'Work · Log in' })
    await expect(card.getByRole('button', { name: 'Sign in' })).toBeVisible()
    const details = await openDetails(page, 'Details')
    const task = taskRow(details, 'Log in')
    await expect(task).toHaveAttribute('data-work-status', 'working')
    await page.screenshot({ path: 'test-results/fallback-came-back-thread-works.png' })

    unlinkSync(file(botId, 'thread-signedout'))
    await signIn(page, made)
    await expect(card).toContainText('Signed in', { timeout: 30_000 })
    letGo(botId)

    await expect(task).toHaveAttribute('data-work-status', 'done', { timeout: 30_000 })
    await expect(card).toHaveCount(1)
    await task.locator('.work-row-open').click()
    await wentBack(details.locator('.thread-chat'))
    await page.screenshot({ path: 'test-results/fallback-came-back-thread.png' })
  } finally {
    await cleanUp(page, made)
    await browser.close()
  }
})
