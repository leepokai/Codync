import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, openPage, rosterRow } from './sandbox.ts'

// A scripted agent that calls the team tool a message names and replies with its answer (host/tests/fixtures/team_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')

type Bot = { id: string; name: string; mode: string; manageTeam: boolean; createdBy?: string | null }

/** The bot as the host has it now, once `change` is made. */
const update = async (page: Page, id: string, change: object = {}) =>
  (await api<{ bot: Bot }>(page, 'updateBot', { id, ...change })).bot

// A team change is settled on the manager's current settings when it is written, not on those its card came up with.
test("an allowed team change is made on the manager's settings as they are then", async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const lead = `Manager e2e ${stamp}`
  const made = (name: string) => `${name} e2e ${stamp}`
  const ids: string[] = []
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name: lead, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'auto',
    })
    const leadId = bot.id
    ids.push(leadId)
    await update(page, leadId, { manageTeam: true })
    await openPage(page, 'Bots')
    await rosterRow(page, lead).click()

    /** Has the manager call `tool`, runs `meanwhile` while its card waits, then allows the card in the chat: the answer
     * contains `reply`. Returns the id of the bot the call answered with, if any. */
    const allow = async (tool: string, args: object, meanwhile: () => Promise<unknown>, reply: string) => {
      const before = await page.locator('.message.agent').count()
      await api(page, 'send', { botId: leadId, text: `MANAGE ${tool} ${JSON.stringify(args)}` })
      const card = page.locator('.permission-card')
      await expect(card).toBeVisible({ timeout: 20_000 })
      await meanwhile()
      await card.getByRole('button', { name: 'Allow once' }).click()
      const answer = page.locator('.message.agent').nth(before)
      await expect(answer).toContainText(/Done: |Refused: /, { timeout: 20_000 })
      const text = await answer.innerText()
      const id = /Done: .*?"id":\s*"([^"]+)"/s.exec(text)?.[1]
      if (id && !ids.includes(id)) ids.push(id) // for the cleanup, also when it shouldn't have been made
      expect(text).toContain(reply)
      return id
    }

    const kept = (await allow('create_bot', { name: made('Kept') }, async () => {}, 'Done: '))!
    expect(await update(page, kept)).toMatchObject({ name: made('Kept'), createdBy: leadId, mode: 'auto' })

    await allow('create_bot', { name: made('Moved') }, () => update(page, leadId, { mode: 'ask' }),
      'Refused: The user changed your mode, connectors, agent MCP setting or skills while your approval card waited')

    const details = await openDetails(page, 'Settings')
    const manages = details.getByRole('switch', { name: /Manage the team/ })
    const manage = async (on: boolean) => {
      await manages.click()
      await expect(manages).toBeChecked({ checked: on })
      await expect.poll(async () => (await update(page, leadId)).manageTeam).toBe(on)
    }
    await allow('create_bot', { name: made('Late') }, () => manage(false), 'Refused: this bot may not manage the team')
    await manage(true)
    await allow('update_bot', { botId: kept, name: made('Renamed') }, () => manage(false), 'Refused: this bot may not manage the team')

    await expect(rosterRow(page, made('Kept'))).toBeVisible()
    for (const name of ['Moved', 'Late', 'Renamed']) await expect(rosterRow(page, made(name))).toHaveCount(0)

    // The line that says a bot was created opens its chat, and is only words once that bot is gone.
    const line = `Created bot ${made('Kept')}`
    const opens = page.locator('.chat-plan-notice', { hasText: line })
    const shown = page.locator('.roster-row[aria-current]')
    await opens.click()
    await expect(shown).toContainText(made('Kept'))
    await rosterRow(page, lead).click()
    await expect(opens).toBeVisible()
    await api(page, 'deleteBot', { botId: kept })
    await expect(page.locator('.chat-notice', { hasText: line })).toBeVisible()
    await expect(opens).toHaveCount(0)
  } finally {
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
