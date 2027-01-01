import { test, expect, type Page } from '@playwright/test'
import { unlinkSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agent } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { addAccount, api, attach, dropLoginProfile, echoBot, openDetails, openPage, rosterRow, sandbox, signedInAccount, standInAgent, typeMessage } from './sandbox.ts'

// A sign-in card goes by itself once nobody needs that sign-in any more, and its bot stops needing the user
// (docs/features/marketplace/sign-in-cards.md).

// A scripted agent whose routine runs ask to sign in (host/tests/fixtures/routine_agent.py).
const routineAgent = resolve(__dirname, '../../../host/tests/fixtures/routine_agent.py')

/** What a test works with: a bot `name`, its chat's sign-in card that names `text`, and a look at the list from another
 * bot's chat, where the bot's row shows whether it needs the user. */
type Walk = {
  page: Page
  stamp: number
  name: string
  create: (bot: object) => Promise<string>
  card: (text: string) => ReturnType<Page['locator']>
  open: () => Promise<void>
  needsUser: (needs: boolean) => Promise<void>
  profiles: string[]
}

/** Runs `walk` beside a second bot, and removes the bots and login profiles it made. */
async function withBots(what: string, walk: (walk: Walk) => Promise<void>) {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [name, other] = [`${what} e2e ${stamp}`, `Elsewhere e2e ${stamp}`]
  const bots: string[] = []
  const profiles: string[] = []
  const open = async () => {
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
  }
  try {
    bots.push((await echoBot(page, other)).id)
    await walk({
      page, stamp, name, open, profiles,
      create: async (bot) => {
        const made = await api<{ bot: { id: string } }>(page, 'createBot', { name, connectors: [], skills: [], notify: false, ...bot })
        bots.push(made.bot.id)
        return made.bot.id
      },
      card: (text) => page.getByRole('log', { name: 'Messages' }).locator('.request-card', { hasText: text }),
      needsUser: async (needs) => {
        await openPage(page, 'Bots')
        await rosterRow(page, other).click()
        await expect(rosterRow(page, name).locator('[data-dot="needsYou"]')).toHaveCount(needs ? 1 : 0)
      },
    })
  } finally {
    // A model panel a failure left open would take the next spec's clicks.
    await page.keyboard.press('Escape').catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of profiles) await dropLoginProfile(page, id).catch(() => {})
    await browser.close()
  }
}

// #1861: the card of a routine's run stayed once its bot ran another agent, and the bot needed the user for good.
test("a routine's sign-in card goes once its bot moves to another agent, and the routine waits for it no more", async () => {
  await withBots('Stale routine card', async ({ page, create, card, open, needsUser, profiles }) => {
    const devin = await standInAgent(page, 'devin')
    await signedInAccount(page, devin, 'E2E takes over', (id) => profiles.push(id))
    const botId = await create({ backend: 'kimi', command: fixtureCommand(routineAgent) })
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', {
      botId, name: 'Morning report', instruction: 'SIGNED_OUT', triggers: [{ type: 'webhook' }], timeoutSeconds: 30,
    })
    await api(page, 'runRoutine', { botId, id: routine.id })
    await open()
    await expect(card('Morning report').getByRole('button', { name: 'Sign in' })).toBeVisible({ timeout: 30_000 })
    await openDetails(page, 'Details')
    const row = page.locator('.routines-card', { hasText: 'Morning report' }).locator('.routine-row')
    await expect(row).toContainText('Waiting for Kimi Code sign-in')
    await needsUser(true)
    await open()
    await page.screenshot({ path: 'test-results/stale-sign-in-cards-routine-before.png' })

    // Picked in the message box, so the agent it leaves stays behind the new one.
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    await page.locator(`.model-picker .model-picker-agent[aria-label="${devin.name} · E2E takes over"]`).click()
    await page.locator('.model-picker').getByRole('option').first().click()
    await page.keyboard.press('Escape')
    await expect(card('Morning report')).toContainText('Cancelled')
    await expect(row).not.toContainText('Waiting for')
    await page.screenshot({ path: 'test-results/stale-sign-in-cards-routine-after.png' })
    await needsUser(false)
  })
})

/** A bot whose own agent is out of usage until the function it returns is called, and whose fallback, a Devin login
 * nobody has signed in, refuses the message too: that fallback's card needs the user. */
async function waitsForFallback({ page, stamp, create, card, open, needsUser, profiles }: Walk) {
  const devin = await standInAgent(page, 'devin')
  const signedOut = await addAccount(page, devin, (id) => profiles.push(id))
  const botId = await create({
    backend: 'custom', command: `${agent('primary')} ${stamp}`, fallbacks: [{ backend: devin.id, loginProfile: signedOut }],
  })
  const limit = join(sandbox().home, 'bots', botId, 'workspace', 'primary.limit')
  writeFileSync(limit, '')
  await open()
  await typeMessage(page, '[needs sign-in] Hello')
  await expect(card(devin.name).getByRole('button', { name: 'Sign in' })).toBeVisible({ timeout: 30_000 })
  await needsUser(true)
  await open()
  return () => unlinkSync(limit)
}

// #1900: a fallback's card stayed after the bot's own agent worked again, and after the fallback was taken away.
test("a fallback's sign-in card goes once the bot's own agent answers again", async () => {
  await withBots('Stale fallback card', async (walk) => {
    const { page, card, needsUser } = walk
    const recover = await waitsForFallback(walk)
    await page.screenshot({ path: 'test-results/stale-sign-in-cards-fallback-before.png' })
    recover()
    const settings = await openDetails(page, 'Settings')
    const back = settings.getByRole('button', { name: 'Switch back' })
    await back.click()
    await expect(back).toHaveCount(0)
    // That its own agent could answer isn't enough: one that fails again would bring the card back.
    await expect(card('Devin').getByRole('button', { name: 'Sign in' })).toBeVisible()
    await typeMessage(page, 'Hello again')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText('primary answered')).toBeVisible({ timeout: 30_000 })
    await expect(card('Devin')).toContainText('Cancelled')
    await page.screenshot({ path: 'test-results/stale-sign-in-cards-fallback-after.png' })
    await needsUser(false)
  })
})

test("a fallback's sign-in card goes once the fallback is taken off the bot's list", async () => {
  await withBots('Dropped fallback card', async (walk) => {
    const { page, card, needsUser } = walk
    await waitsForFallback(walk)
    const settings = await openDetails(page, 'Settings')
    await settings.locator('.fallback-row').getByRole('button', { name: 'Remove' }).click()
    await expect(card('Devin')).toContainText('Cancelled')
    await page.screenshot({ path: 'test-results/stale-sign-in-cards-dropped-after.png' })
    await needsUser(false)
  })
})
