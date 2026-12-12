import { test, expect, type Locator, type Page } from '@playwright/test'
import { api, attach, openPage, withPrefs, workBot } from './sandbox.ts'

// Every loading state draws the app's own thinking orb (a halftone dot disc on a canvas), never a turning arc.

test("the Work capsule's working mark is the thinking orb, and no turning arc is left", async () => {
  const { browser, page } = await attach()
  const name = `Loading orb e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'ADD Wait for the build|HOLD:orb' })

    const capsule = page.locator('.work-capsule')
    await expect(capsule).toContainText('Work ·')
    await expect(capsule.locator('.work-mark canvas')).toBeVisible()
    await capsule.screenshot({ path: test.info().outputPath('work-capsule.png') })
    await page.screenshot({ path: test.info().outputPath('chat.png') })
    await expect(capsule.locator('.work-mark canvas')).toHaveCount(1)
    await expect(page.locator('svg.spinner')).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a working thread is the thinking orb in the Threads panel, the Threads page and its header, never a dot", async () => {
  const { browser, page } = await attach()
  const name = `Working orb e2e ${Date.now()}`
  let botId: string | undefined
  let was: boolean | undefined
  const restore = await withPrefs(page, { appLanguage: 'en', threadsGroup: 'bot', foldedThreadSections: [] })
  try {
    // The task is the bot's own: its row on the Threads page shows its status only with this on.
    was = (await api<{ botThreadStatus?: boolean }>(page, 'hello', {})).botThreadStatus
    await api(page, 'setBotThreadStatus', { enabled: true })
    botId = (await workBot(page, name)).id
    // A ceiling, so a free row shows beside the working one (a new bot has none).
    await api(page, 'updateBot', { id: botId, maxThreads: 3 })
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'ADD Wait for the build|HOLD:row' })

    // The bot's Threads panel: the working row's mark is the orb, a Free row's ring sits in the same slot.
    await page.locator('.work-capsule .work-capsule-open').click()
    const row = page.locator('.details-panel .work-row[data-work-status="working"]', { hasText: 'Wait for the build' })
    await expect(row.locator('.work-mark canvas')).toBeVisible()
    await expect(row.locator('.work-mark canvas')).toHaveCount(1)
    await expect(row.locator('.work-dot')).toHaveCount(0)
    const free = page.locator('.details-panel .work-row.free').first()
    await expect(free.locator('.work-mark .work-dot.waiting')).toBeVisible()
    const x = async (mark: Locator) => (await mark.boundingBox())?.x
    // Polled: the panel is still sliding in when its rows first show.
    await expect.poll(async () => (await x(free.locator('.work-mark'))) === (await x(row.locator('.work-mark')))).toBe(true)
    await page.locator('.details-panel').screenshot({ path: test.info().outputPath('threads-panel.png') })

    // The Threads page's row, then the thread's own header.
    await openPage(page, 'Threads')
    const listed = page.locator('[data-thread-row="Wait for the build"]')
    await expect(listed.locator('.thread-mark .work-mark canvas')).toHaveCount(1)
    await expect(listed.locator('.work-dot')).toHaveCount(0)
    await listed.click()
    const status = page.locator('.window-bar-status')
    await expect(status.locator('.work-mark canvas')).toHaveCount(1)
    await expect(status.locator('.work-dot')).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('thread.png') })
  } finally {
    if (was !== undefined) await api(page, 'setBotThreadStatus', { enabled: was }).catch(() => {})
    await cleanUp(page, botId)
    await restore()
    await browser.close()
  }
})

test('a thread that needs you is the amber listening orb in the Work capsule and the Threads panel, never a dot', async () => {
  const { browser, page } = await attach()
  const name = `Needs you orb e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).click()
    // The scripted agent's PERMISSION brief asks before it goes on (host/tests/fixtures/work_agent.py).
    await api(page, 'send', { botId, text: 'ADD Ask first|PERMISSION' })

    const capsule = page.locator('.work-capsule')
    await expect(capsule).toContainText('Needs you')
    await expect(capsule.locator('.work-mark canvas')).toBeVisible()
    await expect(capsule.locator('.work-dot')).toHaveCount(0)
    await expectNeedsYouOrb(capsule.locator('.work-mark'))
    await capsule.screenshot({ path: test.info().outputPath('needs-you-capsule.png') })

    await capsule.locator('.work-capsule-open').click()
    const row = page.locator('.details-panel .work-row[data-work-status="needsYou"]', { hasText: 'Ask first' })
    await expect(row.locator('.work-mark canvas')).toBeVisible()
    await expect(row.locator('.work-dot, .notification-dot')).toHaveCount(0)
    await expectNeedsYouOrb(row.locator('.work-mark'))
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

/** The needs-you mark, not the working one: a 14px orb in amber (`--warning`; working is 13px and grey), named. */
async function expectNeedsYouOrb(mark: Locator) {
  await expect(mark).toHaveAttribute('aria-label', 'Needs you')
  const look = await mark.locator('canvas').evaluate((canvas) => {
    const probe = document.createElement('span')
    probe.style.color = 'var(--warning)'
    document.body.append(probe)
    const warning = getComputedStyle(probe).color
    probe.remove()
    // The CSS box, which a panel sliding in doesn't scale.
    return { width: (canvas as HTMLCanvasElement).offsetWidth, height: (canvas as HTMLCanvasElement).offsetHeight, amber: getComputedStyle(canvas).color === warning }
  })
  expect(look).toEqual({ width: 14, height: 14, amber: true })
}

async function cleanUp(page: Page, botId: string | undefined) {
  if (!botId) return
  await api(page, 'stopWork', { botId }).catch(() => {})
  await api(page, 'deleteBot', { botId }).catch(() => {})
}
