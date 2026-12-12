import { expect, test } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, openDetails, sandbox, setPref, withPrefs, workBot } from './sandbox.ts'

test('a working thread shows its plan live without unfolding the steps', async () => {
  const { browser, page } = await attach()
  const restorePrefs = await withPrefs(page, { showThinkingDetails: false })
  await page.reload()
  await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
  const name = `Live plan bot e2e ${Date.now()}`
  const title = `Live plan e2e ${Date.now()}`
  let botId: string | undefined
  const release = (suffix: string) => writeFileSync(join(sandbox().home, 'bots', botId!, 'workspace', `release-e2e${suffix}`), '')
  try {
    const bot = await workBot(page, name)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: `ADD ${title}|LIVEPLAN HOLD:e2e` })

    const details = await openDetails(page, 'Details')
    const row = details.locator('.work-row[data-work-status]', { hasText: title })
    await expect(row).toBeVisible({ timeout: 20_000 })
    await row.locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    const pill = thread.locator('.working')
    const plan = pill.locator('.working-plan')
    await expect(pill).toBeVisible({ timeout: 20_000 })
    await expect(plan).toBeVisible()
    await expect(thread.locator('.working-toggle')).toHaveCount(0)

    await expect(plan).toContainText('Plan')
    await expect(plan).toContainText('1/8')
    await expect(plan).toContainText('Inspect the thread working pill')
    await expect(plan).toContainText('Implement the live plan presentation')
    await expect(plan).toContainText('Verify the live update')
    const rows = plan.locator('.plan-checklist-item')
    await expect(rows).toHaveCount(8)
    expect(await rows.evaluateAll((all) => all.map((el) => el.getAttribute('data-plan-status')))).toEqual([
      'completed', 'in_progress', 'pending', 'pending', 'pending', 'pending', 'pending', 'pending',
    ])
    await expect(rows.nth(0).locator('[data-symbol="checkmark.circle.fill"]')).toHaveCount(1)
    await expect(rows.nth(1).locator('[data-symbol="circle.dotted"]')).toHaveCount(1)
    await expect(rows.nth(2).locator('[data-symbol="circle"]')).toHaveCount(1)
    await expect(rows.nth(0).locator('.trace-plan-done')).toHaveCount(1)
    await expect(rows.nth(1).locator('.trace-label-text')).toHaveCSS('font-weight', '600')

    const longBox = await rows.nth(7).boundingBox()
    const pillBox = await pill.boundingBox()
    expect(longBox).not.toBeNull()
    expect(pillBox).not.toBeNull()
    expect(longBox!.x + longBox!.width).toBeLessThanOrEqual(pillBox!.x + pillBox!.width + 1)
    expect(await pill.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
    expect(pillBox!.height).toBeLessThan(320)
    const items = plan.locator('.plan-checklist-items')
    await expect.poll(async () => items.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeGreaterThan(0)

    await setPref(page, 'showThinkingDetails', true)
    const toggle = thread.locator('.working-toggle')
    await expect(toggle).toBeVisible()
    await expect(plan).toBeVisible()
    await toggle.click()
    await expect(thread.locator('.working-steps')).toBeVisible()
    await expect(thread.locator('.working-steps .plan-checklist-item')).toHaveCount(8)
    await expect(plan).toBeVisible()
    await toggle.click()

    release('')
    await expect(plan).toContainText('2/8', { timeout: 20_000 })
    await expect.poll(async () => rows.evaluateAll((all) => all.map((el) => el.getAttribute('data-plan-status'))), { timeout: 20_000 }).toEqual([
      'completed', 'completed', 'in_progress', 'pending', 'pending', 'pending', 'pending', 'pending',
    ])
    release('again')
  } finally {
    if (botId) {
      try {
        release('')
        release('again')
      } catch { /* the workspace may already be gone */ }
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await restorePrefs()
    await browser.close()
  }
})
