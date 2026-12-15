import { test, expect } from '@playwright/test'
import { api, attach, openPage, planUnavailable, workBot } from './sandbox.ts'

// A plan thread's choice card is the newest thing in its transcript, as in a chat: the plan was saved and the agent's
// words came before it, so it sits at the bottom, by the message box, not above them. The scripted agent
// host/tests/fixtures/work_agent.py runs `PLAN:save` (saves a plan) and `PLAN:ask` (`request_decision`), then replies.
const topic = 'Order PLAN:save PLAN:ask'

test('a plan thread with a question card waits under Needs you and shows the card below everything before it', async () => {
  const { browser, page } = await attach()
  const name = `Plan order e2e ${Date.now()}`
  try {
    const botId = (await workBot(page, name)).id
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
  } finally {
    await browser.close()
  }
})
