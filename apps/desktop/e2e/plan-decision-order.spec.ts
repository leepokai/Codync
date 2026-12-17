import { test, expect } from '@playwright/test'
import { api, attach, openPage, planUnavailable, setViewport, useEnglish, workBot } from './sandbox.ts'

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

const longTopic = 'Order long PLAN:save PLAN:longask'

test('a long pinned card is capped and scrolls in its area instead of hiding the composer', async ({}, info) => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  // A short window: 45% of its height is the pinned area's cap.
  await setViewport(cdp, 1100, 640)
  const name = `Plan long card e2e ${Date.now()}`
  try {
    const botId = (await workBot(page, name)).id
    await api(page, 'send', { botId, text: `/plan ${longTopic}`, clientNonce: `plan-long-${Date.now()}` })
    const unavailable = await planUnavailable(page, botId)
    if (unavailable) {
      await expect.poll(async () => {
        const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
        return entries.some((e) => e.kind === 'notice' && e.data.text === `The plan thread didn't open: ${unavailable.text}`)
      }).toBe(true)
      return
    }
    await openPage(page, 'Threads')
    await expect(page.locator('section[aria-label="Needs you"] .thread-row', { hasText: longTopic })).toBeVisible()
    await page.locator('aside.sidebar .thread-row', { hasText: longTopic }).click()
    const thread = page.locator('.thread-chat[data-work-thread]').filter({ visible: true }).first()
    const area = thread.locator('.thread-pinned-decision')
    const options = area.locator('.decision-option:not(.decision-own)')
    await expect(options).toHaveCount(12)
    // Where the question, the first and the last option sit inside the pinned area, on screen coordinates.
    const seen = () =>
      area.evaluate((el) => {
        const box = el.getBoundingClientRect()
        const rows = Array.from(el.querySelectorAll('.decision-option:not(.decision-own)'), (o) => o.getBoundingClientRect())
        const question = el.querySelector('.decision-card-question')?.getBoundingClientRect()
        return {
          top: box.top,
          bottom: box.bottom,
          height: box.height,
          questionTop: question?.top ?? -1,
          firstBottom: rows[0]?.bottom ?? -1,
          lastTop: rows.at(-1)?.top ?? -1,
          lastBottom: rows.at(-1)?.bottom ?? -1,
          scrollHeight: el.scrollHeight,
          clientHeight: el.clientHeight,
        }
      })
    const before = await seen()
    // Capped at 45% of the 640px window, and taller inside than out: what does not fit scrolls.
    expect(before.height).toBeLessThanOrEqual(640 * 0.45 + 1)
    expect(before.scrollHeight).toBeGreaterThan(before.clientHeight)
    // The question and the first option read without scrolling; the last one is still below the area.
    expect(before.questionTop).toBeGreaterThanOrEqual(before.top - 1)
    expect(before.firstBottom).toBeLessThanOrEqual(before.bottom + 1)
    expect(before.lastTop).toBeGreaterThan(before.bottom)
    // The composer stays under the capped area, on screen.
    const areaBox = await area.boundingBox()
    const composerBox = await thread.locator('.composer').boundingBox()
    expect(areaBox).not.toBeNull()
    expect(composerBox).not.toBeNull()
    expect(areaBox!.y + areaBox!.height).toBeLessThanOrEqual(composerBox!.y + 1)
    await page.screenshot({ path: info.outputPath('long-card-capped.png') })
    // Scrolling the pinned area brings the last option into it.
    await area.evaluate((el) => {
      el.scrollTop = el.scrollHeight
    })
    await expect.poll(async () => {
      const now = await seen()
      return now.lastTop >= now.top - 1 && now.lastBottom <= now.bottom + 1
    }).toBe(true)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
