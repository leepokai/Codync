import { expect, test } from '@playwright/test'
import { unlinkSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { agent } from './fallback-bot.ts'
import { api, attach, sandbox } from './sandbox.ts'

type Run = { run: { id: string; status: string; steps: { id: string; status: string; canRetry?: boolean }[] } }

for (const solo of [false, true]) {
  test(solo ? 'a failed standalone step can be retried on the canvas' : 'only the required failure offers Retry and its earlier attempts stay in the run', async () => {
    const { browser, page } = await attach()
    let botId = ''
    let id = ''
    try {
      const title = `Retry e2e ${Date.now()}`
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
        name: 'Starter ' + title, backend: 'custom', command: agent('retry'), connectors: [], skills: [], notify: false,
      })
      botId = bot.id
      const refusal = join(sandbox().home, 'bots', botId, 'workspace', 'retry.refusal')
      writeFileSync(refusal, '')
      const script = `export const meta = { name: "${title}" }
await agent("Optional", {bot:"${botId}"})
return await agent("Required", {bot:"${botId}", required:true})`
      const { workflow } = await api<{ workflow: { id: string } }>(page, 'createWorkflow', solo ? { title } : { title, script })
      id = workflow.id
      if (solo) {
        await api(page, 'saveWorkflowGraph', { id, baseRevision: 1, graph: {
          nodes: [{ id: 'a', kind: 'agent', at: { x: 80, y: 80 }, fields: { botId, task: 'Check' } }], edges: [],
        } })
      }
      await page.locator('.nav-rail [data-page="workflows"]').click()
      await page.locator('aside.sidebar button.thread-row', { hasText: title }).click()
      const panel = page.locator(solo ? '.workflow-node[data-node="a"]' : '.workflow-calls')
      const retry = panel.getByRole('button', { name: 'Retry', exact: true })
      if (solo) {
        await panel.locator('button.workflow-run').dispatchEvent('click')
        await expect(retry).toBeVisible({ timeout: 20_000 })
        unlinkSync(refusal)
        await retry.dispatchEvent('click')
        await expect(panel).toContainText('retry answered', { timeout: 20_000 })
      } else {
        await page.locator('button.workflow-run-now').click()
        const review = page.locator('.workflow-review')
        await review.locator('.choice-picker').first().click()
        await page.getByText('Starter ' + title, { exact: true }).last().click()
        await review.getByRole('button', { name: 'Allow once' }).click()
        await expect(review).toHaveCount(0)
        await expect(retry).toBeVisible({ timeout: 20_000 })
        const { runs } = await api<{ runs: { id: string }[] }>(page, 'workflowRuns', { id, limit: 1 })
        const read = async () => (await api<Run>(page, 'workflowRun', { runId: runs[0]!.id })).run
        const flags = async () => (await read()).steps.map((s) => !!s.canRetry)
        expect(await flags()).toEqual([false, true])
        await retry.click()
        await expect.poll(flags, { timeout: 20_000 }).toEqual([false, false, true])
        unlinkSync(refusal)
        await retry.click()
        await expect.poll(async () => (await read()).status, { timeout: 20_000 }).toBe('done')
        expect((await read()).steps.map((s) => s.status)).toEqual(['failed', 'failed', 'failed', 'done'])
      }
      await expect(retry).toHaveCount(0)
    } finally {
      if (id) await api(page, 'deleteWorkflow', { id }).catch(() => {})
      if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
      await browser.close()
    }
  })
}
