import { test, expect } from '@playwright/test'
import { api, attach, openPage, planUnavailable, useEnglish, workBot } from './sandbox.ts'

// A plan thread's choice card waits pinned over the message box, out of the scrolling rows, so it is visible without
// scrolling however much the agent wrote after asking. The scripted agent host/tests/fixtures/work_agent.py runs
// `PLAN:save` (saves a plan) and `PLAN:ask` (`request_decision`), then replies.
const topic = 'Order PLAN:save PLAN:ask'

// Its selectors read the app's English text (Needs you), whatever the sandbox machine's language.
useEnglish()

test('a plan thread with a question card waits under Needs you with the card pinned over the message box', async () => {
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
    await expect(thread.locator('.chat-plan-notice', { hasText: 'Plan saved' })).toBeVisible()
    // Pinned over the message box, not a scrolling row.
    const pinned = thread.locator('.thread-pinned-decision .decision-card', { hasText: 'Which?' })
    await expect(pinned).toBeVisible()
    await expect(thread.locator('.chat-row .decision-card')).toHaveCount(0)
    const cardBox = await pinned.boundingBox()
    const composerBox = await thread.locator('.composer').boundingBox()
    expect(cardBox).not.toBeNull()
    expect(composerBox).not.toBeNull()
    expect(cardBox!.y + cardBox!.height).toBeLessThanOrEqual(composerBox!.y + 1)
  } finally {
    await browser.close()
  }
})
