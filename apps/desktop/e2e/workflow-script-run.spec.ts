import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// A scripted agent that answers each message with `mode <its mode> · <the message>` (host/tests/fixtures/mode_agent.py).
const echoAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/mode_agent.py')

type Run = { run: { id: string; status: string; output?: string | null; error?: string | null } }

test('a script workflow calls a bot, posts a notice and ends done with its return value', async () => {
  const { browser, page } = await attach()
  let workflowId = ''
  let botId = ''
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: `Workflow script e2e ${Date.now()}`, backend: 'custom', command: fixtureCommand(echoAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const title = `Script e2e ${Date.now()}`
    const script = `export const meta = { name: ${JSON.stringify(title)}, description: "", phases: [{ title: "Ask" }] }
  phase("Ask")
  const reply = await agent(args.input, { bot: ${JSON.stringify(botId)}, required: true, label: "Read question" })
  await approval("Continue?")
  await output({ target: "notify", text: reply })
  return reply
`
    const { workflow } = await api<{ workflow: { id: string; source: string } }>(page, 'createWorkflow', { title, script })
    workflowId = workflow.id
    expect(workflow.source).toBe('script')
    const started = await api<Run>(page, 'startWorkflowRun', { id: workflowId, requestId: `e2e-${Date.now()}`, input: 'hello' })
    await page.locator('.nav-rail [data-page="workflows"]').click()
    await page.locator('aside.sidebar button.thread-row', { hasText: title }).click()
    const calls = page.locator('.workflow-calls')
    await expect(calls.getByText('Ask', { exact: true })).toHaveCount(1, { timeout: 20_000 })
    await expect(calls.getByText('Read question')).toBeVisible()
    await expect(calls.getByText('Custom command')).toBeVisible()
    await calls.getByRole('button', { name: 'Activity', exact: true }).click()
    await expect(calls.locator('.workflow-activity')).toContainText('hello')
    if (process.env.WORKFLOW_LOG_SHOT) await calls.screenshot({ path: process.env.WORKFLOW_LOG_SHOT })
    await calls.getByRole('button', { name: 'Show less', exact: true }).click()
    await expect(calls.locator('.workflow-activity')).toHaveCount(0)
    await calls.getByRole('button', { name: 'Approve', exact: true }).click()
    const read = async () => (await api<Run>(page, 'workflowRun', { runId: started.run.id })).run
    await expect.poll(async () => (await read()).status, { timeout: 30_000 }).not.toMatch(/running|approval/)
    const run = await read()
    expect(run.status, run.error ?? '').toBe('done')
    expect(run.output).toContain('hello')
  } finally {
    if (workflowId) await api(page, 'deleteWorkflow', { id: workflowId }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
