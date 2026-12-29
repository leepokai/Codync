import { expect, test } from '@playwright/test'
import { randomUUID } from 'node:crypto'
import { attach, hostStore, shoot } from './sandbox.ts'

test('a native Claude workflow opens its reported phases without run or edit buttons', async () => {
  const id = randomUUID()
  const now = Date.now()
  const steps = {
    phase: { type: 'workflow_phase', index: 0, title: 'Verify changes' },
    agent: { type: 'workflow_agent', index: 0, phaseIndex: 0, label: 'Check the examples', state: 'done', model: 'sonnet' },
  }
  const { browser, page } = await attach()
  try {
    hostStore((db) => db.prepare(`INSERT INTO native_workflow_runs(id,bot_id,task,title,started,ended,status,steps)
      VALUES(?,?,?,'Review examples',?,?,'done',?)`).run(id, id, id, now - 5000, now, JSON.stringify(steps)))
    // Direct fixture insertion sends no Host event. Reconnect to read the stored run.
    await page.reload()
    await page.locator('.nav-rail [data-page="workflows"]').click()
    await page.locator('aside.sidebar button.thread-row', { hasText: 'Claude Code · Review examples' }).click({ timeout: 10000 })
    const view = page.locator('.workflow-observation')
    await expect(view.getByText('Read only')).toBeVisible()
    await expect(view.getByText('Verify changes')).toBeVisible()
    await expect(view.getByText('Check the examples')).toBeVisible()
    await expect(view.getByText(/Claude Code · sonnet/)).toBeVisible()
    await expect(view.getByRole('button')).toHaveCount(0)
    if (process.env.NATIVE_WORKFLOW_SHOT) await shoot(view, process.env.NATIVE_WORKFLOW_SHOT)
  } finally {
    hostStore((db) => db.prepare('DELETE FROM native_workflow_runs WHERE id=?').run(id))
    await page.reload()
    await browser.close()
  }
})
