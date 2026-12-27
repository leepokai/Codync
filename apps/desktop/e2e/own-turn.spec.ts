import { test, expect, type Page } from '@playwright/test'
import { renameSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agent as relayAgent } from './fallback-bot.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow, typeMessage } from './sandbox.ts'

// Begins a turn by itself when the file `wake` appears in its folder, saying what the file says.
const agent = resolve(__dirname, '../../../host/tests/fixtures/own_turn_agent.py')

type Bot = { id: string; cwd: string; status: string }

/** Has the agent begin a turn that says `said`, written whole before the agent can read it. */
function wake(bot: Bot, said: string) {
  writeFileSync(join(bot.cwd, 'waking'), said)
  renameSync(join(bot.cwd, 'waking'), join(bot.cwd, 'wake'))
}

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
