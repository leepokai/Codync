import { test, expect, type Page } from '@playwright/test'
import { resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openPage, planUnavailable, showView, sidePanel, workBot } from './sandbox.ts'

// The choice card a thread waits on is its last row, by the message box, however much the agent wrote after asking
// (docs/features/work.md, "Asking and sharing from a thread"): `request_decision` returns at once. The scripted agent
// host/tests/fixtures/work_agent.py runs `PLAN:save` (saves a plan) and `PLAN:ask` (`request_decision`) in a plan
// thread, then replies; a task whose brief says `ASK` asks in the bot's chat, then reports.
interface Task { id: string; title: string; status: string; thread?: string | null }
const work = async (page: Page, botId: string) => (await api<{ bot: { work: Task[] } }>(page, 'updateBot', { id: botId })).bot.work

// An unanswered card can keep its task alive and block the next spec's host update.
async function finish(page: Page, botId?: string) {
  try {
    if (botId) await api(page, 'deleteBot', { botId })
  } finally {
    await page.context().browser()?.close()
  }
}

test('a plan thread with a question card waits under Needs you, shows the card last and takes own words on it', async () => {
  const { page } = await attach()
  const name = `Plan order e2e ${Date.now()}`
  // Its own title on each run: a burn-in repeats the test in the same app.
  const topic = `Order ${Date.now()} PLAN:save PLAN:ask`
  let created: string | undefined
  try {
    const botId = (await workBot(page, name)).id
    created = botId
    await api(page, 'send', { botId, text: `/plan ${topic}`, clientNonce: `plan-order-${Date.now()}` })
    const unavailable = await planUnavailable(page, botId)
    if (unavailable) {
      // No plan mode on this computer (no OS sandbox for its agent): the host refuses it in the chat, saying why.
      await expect.poll(async () => {
        const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
        return entries.some((e) => e.kind === 'notice' && e.data.text === `The plan thread didn't open: ${unavailable.text}`)
      }).toBe(true)
      return
    }
    await openPage(page, 'Threads')
    // Its question's card waits for the user, so it lists under Needs you (not as an idle plan under Recent).
    await expect(page.locator('section[aria-label="Needs you"] .thread-row', { hasText: topic })).toBeVisible()
    await page.locator('aside.sidebar .thread-row', { hasText: topic }).click()
    const thread = page.locator('.thread-chat[data-work-thread]').filter({ visible: true }).first()
    const card = thread.locator('.decision-card', { hasText: 'Which?' })
    await expect(card).toBeVisible()
    await expect(thread.locator('.chat-plan-notice', { hasText: 'Plan saved' })).toBeVisible()
    const rows = thread.locator('.chat-row')
    await expect(rows.last().locator('.decision-card', { hasText: 'Which?' })).toBeVisible()
    await expect(rows.nth(0).locator('.decision-card')).toHaveCount(0)

    // Own words on the card go to the thread as the user's message there, and answer the card.
    await card.getByPlaceholder('Something else').fill('Neither, keep it small')
    await card.getByPlaceholder('Something else').press('Enter')
    await expect(thread.locator('.chat-row', { hasText: 'Neither, keep it small' }).first()).toBeVisible()
    await expect(card.locator('.decision-outcome')).toHaveText('Neither, keep it small')
    await expect(page.locator('section[aria-label="Needs you"] .thread-row', { hasText: topic })).toHaveCount(0)
  } finally {
    await finish(page, created)
  }
})

test("a task's card from the bot's chat is its thread's last row, under the report that came after it", async () => {
  const { page } = await attach()
  const name = `Task card order e2e ${Date.now()}`
  const title = `Card order ${Date.now()}`
  let created: string | undefined
  try {
    const botId = (await workBot(page, name)).id
    created = botId
    await api(page, 'send', { botId, text: `ADD ${title}|ASK` })
    // It asked (needs you) and its turn went on to its report after the card.
    await expect.poll(async () => (await work(page, botId)).find((t) => t.title === title)?.status).toBe('needsYou')
    await openPage(page, 'Threads')
    await page.locator('aside.sidebar .thread-row', { hasText: title }).click()
    const thread = page.locator('.thread-chat[data-work-thread]').filter({ visible: true }).first()
    await expect(thread.locator('.chat-row', { hasText: 'Asked:' }).first()).toBeVisible()
    await expect(thread.locator('.chat-row').last().locator('.decision-card', { hasText: 'Which?' })).toBeVisible()
  } finally {
    await finish(page, created)
  }
})

test("own words on the bot's own card in a thread's Side chat answer it in the chat, not the thread", async () => {
  const { page } = await attach()
  const name = `Side chat card e2e ${Date.now()}`
  const title = `Side card ${Date.now()}`
  let botId: string | undefined
  try {
    const command = fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/team_agent.py'))
    botId = (await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], skills: [], notify: false })).bot.id
    await api(page, 'startThread', { botId, text: title })
    await api(page, 'send', { botId, text: 'ASK Which way?|Left|Right' })
    await openPage(page, 'Threads')
    await page.locator('aside.sidebar .thread-row', { hasText: title }).click()
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await showView(sidePanel(page), 'Side chat')
    const card = page.locator('.side-chat .decision-card', { hasText: 'Which way?' })
    await card.getByPlaceholder('Something else').fill('Neither, go up')
    await card.getByPlaceholder('Something else').press('Enter')
    // The bot's card closes with the words, which are the user's message in the bot's chat.
    await expect(card.locator('.decision-outcome')).toHaveText('Neither, go up')
    const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
    expect(entries.some((e) => e.kind === 'user' && e.data.text === 'Neither, go up')).toBe(true)
  } finally {
    await finish(page, botId)
  }
})
