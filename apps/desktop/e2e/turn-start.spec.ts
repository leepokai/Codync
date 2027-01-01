import { test, expect, type Page } from '@playwright/test'
import { rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, jsonLines, rosterRow, typeMessage } from './sandbox.ts'

// A scripted agent that opens each session on its model `small` and holds up the switch to the bot's, before it takes a
// message: with the file `asks` in the bot's folder it asks the user first, as Hermes does, and with `silent` it never
// answers. A reply names the model it came from and how many messages its session heard
// (host/tests/fixtures/switch_asking_agent.py). Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/switch_asking_agent.py')

type Held = {
  page: Page
  name: string
  /** Waits until the agent was asked for the model. */
  holdsUp: () => Promise<void>
  /** The `silent` agent answers from now on. */
  answersAgain: () => void
}

/** Runs `check` in the open chat of a new bot on the model `big`, whose agent holds up every switch to it as `how` says. */
async function heldBot(how: 'asks' | 'silent', check: (held: Held) => Promise<void>) {
  const { browser, page } = await attach()
  const name = `Turn start e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), model: 'big', connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    writeFileSync(join(bot.cwd, how), '')
    await rosterRow(page, name).click()
    // The agent logs each request it gets.
    const asked = () => jsonLines(join(bot.cwd, 'requests.jsonl')).some((request) => request.method === 'session/set_config_option')
    await check({
      page,
      name,
      holdsUp: () => expect.poll(asked, { timeout: 30_000 }).toBe(true),
      answersAgain: () => rmSync(join(bot.cwd, how)),
    })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
}

const replies = (page: Page) => page.locator('.transcript .message.agent')
const stopButton = (page: Page) => page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })

test('what an agent asks before it takes the message is a card, and Allow has the message answered', async () => {
  await heldBot('asks', async ({ page, name }) => {
    await typeMessage(page, 'count the walnuts')
    const card = page.locator('.transcript .permission-card')
    await expect(card).toContainText('Large context switch: big', { timeout: 30_000 })
    await expect(rosterRow(page, name)).toContainText('Needs approval')
    await expect(replies(page), 'the message waits for the answer').toHaveCount(0)
    await animationsDone(page.locator('.transcript'))
    await page.screenshot({ path: test.info().outputPath('turn-start-card.png') })

    await card.getByRole('button', { name: 'Switch anyway' }).click()
    await expect(replies(page)).toHaveText(/on big, 1 heard/)
    await expect(card).toHaveCount(0)
    await expect(rosterRow(page, name)).not.toContainText('Needs approval')
  })
})

test('turned down, the message is answered on the model the conversation was on, and the chat says so', async () => {
  await heldBot('asks', async ({ page }) => {
    await typeMessage(page, 'count the walnuts')
    const card = page.locator('.transcript .permission-card')
    await card.getByRole('button', { name: 'Cancel' }).click({ timeout: 30_000 })
    await expect(replies(page)).toHaveText(/on small, 1 heard/)
    await expect(page.locator('.transcript')).toContainText(
      'You turned down the switch to big, so this conversation stays on small. To stop being asked, pick that one under Model.',
    )
    await animationsDone(page.locator('.transcript'))
    await page.screenshot({ path: test.info().outputPath('turn-start-turned-down.png') })
  })
})

for (const [ends, end] of [
  ['Stop', (page: Page) => stopButton(page).click()],
  ['A new session', (page: Page) => typeMessage(page, '/new')],
] as const) {
  test(`${ends} frees a bot whose agent never answers as a turn starts, and the next message is answered`, async () => {
    await heldBot('silent', async ({ page, holdsUp, answersAgain }) => {
      await typeMessage(page, 'count the walnuts')
      await holdsUp()
      await expect(page.locator('.working-status')).toContainText('Starting agent…')
      await end(page)
      // The agent has three minutes to answer: the bot doesn't wait for them.
      await expect(stopButton(page)).toHaveCount(0, { timeout: 8_000 })
      await page.screenshot({ path: test.info().outputPath('turn-start-freed.png') })

      answersAgain()
      await typeMessage(page, 'and the hazelnuts')
      await expect(replies(page)).toHaveText(/on big, 1 heard/, { timeout: 30_000 })
    })
  })
}
