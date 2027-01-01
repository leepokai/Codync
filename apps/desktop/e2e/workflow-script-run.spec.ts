import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, shoot } from './sandbox.ts'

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
    await expect(calls.locator('.workflow-call-title', { hasText: 'Read question' })).toBeVisible()
    await expect(calls.getByText('Custom command')).toBeVisible()
    const activity = calls.getByRole('button', { name: /Activity.*Read question.*Done/ })
    await expect(activity).toHaveAccessibleName(/Done.*\d+s/)
    await expect(activity).toHaveAttribute('aria-expanded', 'false')
    await expect(calls.getByText('Done', { exact: true })).toHaveCount(0)
    await expect(calls.getByText('Activity', { exact: true })).toHaveCount(0)
    await expect(calls.getByRole('img', { name: 'Done' })).toBeVisible()
    if (process.env.WORKFLOW_PANEL_SHOT) await shoot(calls, process.env.WORKFLOW_PANEL_SHOT)
    const heading = calls.locator('.workflow-call-heading')
    await heading.click()
    await expect(activity).not.toBeVisible()
    await heading.click()
    await activity.press('Enter')
    await expect(calls.locator('.workflow-activity')).toContainText('hello')
    const originalLog = await calls.locator('.workflow-activity').elementHandle()
    await heading.click()
    await heading.click()
    expect(await originalLog.evaluate(el => el.isConnected)).toBe(true)
    if (process.env.WORKFLOW_LOG_SHOT) await shoot(calls, process.env.WORKFLOW_LOG_SHOT)
    await calls.getByRole('button', { name: /Show less.*Read question/ }).click()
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

test('review a local workflow and distinguish one run from a remembered grant', async () => {
  const { browser, page } = await attach()
  const name = 'Review starter ' + Date.now()
  const title = 'Review run ' + Date.now()
  let workflowId = ''
  let botId = ''
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(echoAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const script = 'export const meta = {name:' + JSON.stringify(title) + '}\nreturn await agent(args.input, {label:"Inspect changes",required:true})'
    const { workflow } = await api<{ workflow: { id: string } }>(page, 'createWorkflow', { title, script })
    workflowId = workflow.id
    await page.locator('.nav-rail [data-page="workflows"]').click()
    await page.locator('aside.sidebar button.thread-row', { hasText: title }).click()
    await page.locator('.workflow-run-now').click()
    const dialog = page.locator('.workflow-review')
    await dialog.locator('.choice-picker').first().click()
    await page.getByText(name, { exact: true }).last().click()
    await expect(dialog.getByText(/Inspect changes/)).toBeVisible()
    const source = dialog.getByRole('button', { name: 'Script', exact: true })
    await source.click()
    await expect(dialog.locator('textarea')).toHaveValue(script)
    await source.click()
    await dialog.getByRole('button', { name: 'Settings' }).click()
    await expect(dialog.getByText('Steps at once', { exact: true })).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'Allow once' })).toBeDisabled()
    await dialog.getByRole('button', { name: 'Save', exact: true }).click()
    const step = dialog.locator('.choice-picker').nth(2)
    await step.click()
    await page.getByText('codex', { exact: true }).last().click()
    await expect(dialog.getByText(/Inspect changes.*codex/i)).toBeVisible()
    await step.click()
    await page.getByText('Default', { exact: true }).last().click()
    await expect(step).toHaveText('Default')
    if (process.env.WORKFLOW_REVIEW_SHOT) await shoot(dialog, process.env.WORKFLOW_REVIEW_SHOT)
    await dialog.getByLabel('Input').fill('{')
    await dialog.getByRole('button', { name: 'Allow once' }).click()
    await expect(dialog.getByText(/JSON/i)).toBeVisible()
    expect((await api<{ runs: unknown[] }>(page, 'workflowRuns', { id: workflowId })).runs).toEqual([])
    await dialog.getByLabel('Input').fill('{"input":"Check files"}')
    await dialog.getByRole('button', { name: 'Allow once' }).click()
    await expect(dialog).toHaveCount(0)
    const runs = async () => (await api<{ runs: { status: string }[] }>(page, 'workflowRuns', { id: workflowId })).runs
    const completed = async () => (await runs()).filter(r => r.status === 'done').length
    await expect.poll(completed, { timeout: 30_000 }).toBe(1)
    // The bridge rejects with a plain object, so verify the observable run count as well.
    await expect(api(page, 'startWorkflowRun', { id: workflowId, requestId: crypto.randomUUID() })).rejects.toThrow()
    expect(await runs()).toHaveLength(1)
    await page.locator('.workflow-run-now').click()
    await dialog.locator('.choice-picker').first().click()
    await page.getByText(name, { exact: true }).last().click()
    await expect(dialog.getByText(/Inspect changes/)).toBeVisible()
    await dialog.getByLabel('Input').fill('{"input":"Remember"}')
    await dialog.getByRole('button', { name: 'Always allow this version' }).click()
    await expect(dialog).toHaveCount(0)
    await expect.poll(completed, { timeout: 30_000 }).toBe(2)
    await api(page, 'startWorkflowRun', { id: workflowId, requestId: crypto.randomUUID(), args: { input: 'Again' } })
    await expect.poll(completed, { timeout: 30_000 }).toBe(3)
  } finally {
    if (workflowId) await api(page, 'deleteWorkflow', { id: workflowId }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
