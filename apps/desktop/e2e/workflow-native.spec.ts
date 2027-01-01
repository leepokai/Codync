import { expect, test } from '@playwright/test'
import { randomUUID } from 'node:crypto'
import { attach, hostStore, shoot } from './sandbox.ts'

test('a native Claude workflow opens its reported phases without run or edit buttons', async () => {
  const id = randomUUID()
  const now = Date.now()
  const rows = Object.fromEntries(Array.from({ length: 51 }, (_, n) => {
    const index = n + 1
    return [`step-${String(index).padStart(2, '0')}`, {
      index, phaseIndex: 0, type: 'workflow_agent', label: `Check file ${index}`, state: index === 51 ? 'failed' : 'done',
    }]
  }))
  const steps = {
    ...rows,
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
    // The first 50 rows include the initial agent. The last failed step stays in view.
    await expect(view.getByText('Check file 51', { exact: true })).toBeVisible()
    const extra = view.getByText('Check file 50', { exact: true })
    await expect(extra).toHaveCount(0)
    await expect(view.getByRole('button')).toHaveCount(1)
    await view.getByRole('button', { name: 'Show more' }).click()
    await expect(extra).toBeVisible()
    await view.getByRole('button', { name: 'Show less' }).click()
    await expect(extra).toHaveCount(0)
    await expect(view.getByText('Check file 51', { exact: true })).toBeVisible()
    if (process.env.NATIVE_WORKFLOW_SHOT) await shoot(view, process.env.NATIVE_WORKFLOW_SHOT)
  } finally {
    hostStore((db) => db.prepare('DELETE FROM native_workflow_runs WHERE id=?').run(id))
    await page.reload()
    await browser.close()
  }
})
