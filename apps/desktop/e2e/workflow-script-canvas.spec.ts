import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot, openPage, rosterRow, steerBot } from './sandbox.ts'

type Node = { id: string; kind: string; at: { x: number; y: number }; fields: Record<string, string> }
type Step = { nodeId: string; kind: string; status: string; input: string; output?: string | null }
type Run = { status: string; error?: string | null; graph: { nodes: Node[] }; steps: Step[] }
type Workflow = { id: string; title: string; revision: number; webhooks?: { localUrl: string; secret?: string }[] }

const at = (i: number) => ({ x: 40 + 320 * i, y: 40 })
const trigger = (kind: string): Node => ({ id: 't', kind: 'trigger', at: at(0), fields: { trigger: kind } })

/** Runs `check` with a new bot (by default one that answers each message with its text), then deletes it and the
 * workflows named after it. */
async function withBot(check: (page: Page, botId: string, name: string) => Promise<void>, makeBot = echoBot as (page: Page, name: string) => Promise<{ id: string }>) {
  const { browser, page } = await attach()
  const name = `Script canvas e2e ${Date.now()}`
  let botId = ''
  try {
    botId = (await makeBot(page, name)).id
    await check(page, botId, name)
  } finally {
    const { workflows } = await api<{ workflows: Workflow[] }>(page, 'workflows', {}).catch(() => ({ workflows: [] }))
    for (const { id, title } of workflows) if (title === name) await api(page, 'deleteWorkflow', { id }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
}

/** A script of these statements, as a person or a bot writes one. */
const scriptOf = (name: string, statements: string) => `export const meta = { name: ${JSON.stringify(name)}, description: "" }

${statements}
`

/** Asks the bot for the news and shows its answer. Neither step reads `args.input`. */
const newsScript = (name: string, botId: string) => scriptOf(name, `  const news = await agent("What is new?", { bot: ${JSON.stringify(botId)}, required: true })
  await output({ target: "notify", text: news })`)
const NEWS_LINES = ['What is new? > output', 'trigger > What is new? (only waits)']

async function showWorkflow(page: Page, title: string) {
  await page.locator('.nav-rail [data-page="workflows"]').click()
  await page.locator('aside.sidebar button.thread-row', { hasText: title }).click()
  await expect(page.locator('.workflow-node').first()).toBeVisible()
}

/** Makes a workflow with this canvas and shows it. Returns its id. */
async function openWorkflow(page: Page, title: string, nodes: Node[], edges: unknown[] = []) {
  const { workflow } = await api<{ workflow: Workflow }>(page, 'createWorkflow', { title, graph: { nodes, edges } })
  await showWorkflow(page, title)
  return workflow.id
}

/** Saves what `edit` makes of the shown workflow's script, in the script editor. */
async function editScript(page: Page, id: string, edit: (script: string) => string) {
  await page.locator('.workflow-script-button').click()
  const editor = page.getByRole('textbox', { name: 'Script', exact: true })
  await expect(editor.locator('.cm-line').first()).toBeVisible()
  // CodeMirror only renders its visible lines. Read the entire saved source for this edit.
  const { workflow } = await api<{ workflow: { script: string } }>(page, 'workflow', { id })
  const next = edit(workflow.script)
  expect(next).not.toBe(workflow.script)
  await editor.press('ControlOrMeta+a')
  await page.keyboard.insertText(next)
  await page.locator('.workflow-script-dialog').getByRole('button', { name: 'Save', exact: true }).click()
  await expect(editor).toHaveCount(0)
}

/** The lines the canvas shows, an agent named by its task and any other step by its kind: `condition yes > Fix it.` */
const linesShown = (page: Page) => page.locator('.workflows').evaluate((canvas) => {
  const step = (id: string) => {
    const node = canvas.querySelector(`.workflow-node[data-node="${id}"]`)!
    const kind = /kind-(\w+)/.exec(node.className)![1]!
    return kind === 'agent' ? node.querySelector('textarea')!.value : kind
  }
  return [...canvas.querySelectorAll('path.workflow-edge.hit')].map((path) => {
    const [, from, side, to, type] = /^(.+?)(?:\.(yes|no))?>(.+):(\w+)$/.exec(path.getAttribute('data-edge')!)!
    return `${step(from!)}${side ? ` ${side}` : ''} > ${step(to!)}${type === 'order' ? ' (only waits)' : ''}`
  }).sort()
})

/** The calls a run made, once it is over: each step it carried out, named as [`linesShown`] names it. */
async function callsOf(page: Page, runId: string) {
  const read = async () => (await api<{ run: Run }>(page, 'workflowRun', { runId })).run
  await expect.poll(async () => (await read()).status, { timeout: 30_000 }).not.toMatch(/running|approval/)
  const { status, error, graph, steps } = await read()
  expect(status, error ?? '').toBe('done')
  const calls = steps.filter((s) => s.status === 'done' && (s.kind === 'agent' || s.kind === 'output'))
  return new Map(calls.map((s) => [graph.nodes.find((n) => n.id === s.nodeId)!.fields.task ?? s.kind, s]))
}

test('a script with two steps on each side of a condition is drawn, and a run makes only the calls of the side it took', async () => {
  await withBot(async (page, botId, name) => {
    const id = await openWorkflow(page, name, [trigger('manual')])
    const bot = JSON.stringify(botId)
    await editScript(page, id, () => scriptOf(name, `  const seen = await agent("Look.\\n\\n" + args.input, { bot: ${bot}, required: true })
  if (seen.includes("ship it")) {
    const reply = await agent("Fix it.\\n\\n" + seen, { bot: ${bot}, required: true })
    await output({ target: "notify", text: reply })
  } else {
    const reply = await agent("Say no.", { bot: ${bot}, required: true })
    await output({ target: "notify", text: reply })
  }`))
    await expect.poll(() => linesShown(page)).toEqual([
      'Fix it. > output', 'Look. > condition', 'Say no. > output',
      'condition no > Say no. (only waits)', 'condition yes > Fix it.', 'trigger > Look.',
    ])

    // The canvas's own button starts it with no text: the No side.
    await page.locator('.workflow-run-now').click()
    let runId = ''
    await expect.poll(async () => {
      const { runs } = await api<{ runs: { id: string }[] }>(page, 'workflowRuns', { id, limit: 1 })
      return (runId = runs[0]?.id ?? '')
    }).toBeTruthy()
    const no = await callsOf(page, runId)
    expect([...no.keys()].sort()).toEqual(['Look.', 'Say no.', 'output'])
    expect(no.get('output')!.output).toContain('Say no.')

    const { run } = await api<{ run: { id: string } }>(page, 'startWorkflowRun', { id, requestId: `e2e-${Date.now()}`, input: 'ship it' })
    const yes = await callsOf(page, run.id)
    expect([...yes.keys()].sort()).toEqual(['Fix it.', 'Look.', 'output'])
    expect(yes.get('Fix it.')!.input).toContain('ship it')
    expect(yes.get('output')!.output).toContain('Fix it.')
  })
})

test('a condition drawn on the canvas stays there with its steps and lines when its script is edited', async () => {
  await withBot(async (page, botId, name) => {
    const output = (id: string, y: number): Node => ({ id, kind: 'output', at: { x: at(3).x, y }, fields: { target: 'notify' } })
    const line = (from: string, to: string, branch?: string) =>
      ({ id: `${from}${branch ? `.${branch}` : ''}>${to}:text`, from, to, type: 'text', branch })
    const id = await openWorkflow(page, name, [
      trigger('manual'),
      { id: 'a', kind: 'agent', at: at(1), fields: { botId, task: 'Look.' } },
      { id: 'c', kind: 'condition', at: at(2), fields: { op: 'contains', value: 'ship it' } },
      output('y', 40), output('n', 380),
    ], [line('t', 'a'), line('a', 'c'), line('c', 'y', 'yes'), line('c', 'n', 'no')])
    const places = () => page.locator('.workflow-node').evaluateAll((nodes) =>
      nodes.map((node) => `${node.getAttribute('data-node')} ${(node as HTMLElement).style.transform}`).sort())
    const drawn = await places()

    await editScript(page, id, (script) => script.replace('Look.', 'Look twice.'))
    await expect.poll(() => linesShown(page)).toEqual([
      'Look twice. > condition', 'condition no > output', 'condition yes > output', 'trigger > Look twice.',
    ])
    expect(await places()).toEqual(drawn)
  })
})

test('a webhook starts a script whose first step does not read what it sent', async () => {
  await withBot(async (page, botId, name) => {
    const id = await openWorkflow(page, name, [trigger('webhook')])
    await editScript(page, id, () => newsScript(name, botId))
    await expect.poll(() => linesShown(page)).toEqual(NEWS_LINES)

    const { workflow } = await api<{ workflow: Workflow }>(page, 'workflow', { id, reveal: true })
    const { localUrl, secret } = workflow.webhooks![0]!
    const delivered = await fetch(localUrl, { method: 'POST', headers: { Authorization: `Bearer ${secret}` }, body: '{}' })
    const { runId } = await delivered.json() as { runId: string }
    expect([...(await callsOf(page, runId)).keys()].sort()).toEqual(['What is new?', 'output'])
  })
})

test('a workflow a bot makes starts on the schedule it gave, which its approval card names', async () => {
  await withBot(async (page, botId, name) => {
    const daily = {
      ...trigger('schedule'), fields: { trigger: 'schedule', timezone: 'UTC' },
      schedule: { type: 'cron', expression: '0 9 * * *', timeZone: 'UTC' },
    }
    // A bot's tool asks only while its turn runs: this one's lasts until it is stopped.
    await api(page, 'send', { botId, text: 'Tell me the news every morning.' })
    await expect.poll(async () => (await api<{ bot: { status: string } }>(page, 'updateBot', { id: botId })).bot.status).toBe('working')
    const allow = async () => {
      await openPage(page, 'Bots')
      await rosterRow(page, name).click()
      const card = page.locator('.permission-card', { hasText: `Save workflow: ${name}` })
      // On the card as it comes, before any press: it is part of what the answer allows.
      await expect(card).toContainText('Triggers: Every day at 09:00 · UTC')
      await card.getByRole('button', { name: 'Allow once', exact: true }).click()
    }
    const saving = api(page, 'workflowCall', { botId, name: 'save_workflow', arguments: { title: name, script: newsScript(name, botId), triggers: [daily] } })
    await Promise.all([saving, allow()])

    await showWorkflow(page, name)
    await expect.poll(() => linesShown(page)).toEqual(NEWS_LINES)
    await expect(page.locator('.workflow-node.kind-trigger')).toContainText('Every day at 09:00 · UTC')
  }, (page, name) => steerBot(page, name, 60))
})

test('an unrestricted bot saves and runs its workflow with notices in its chat', async () => {
  await withBot(async (page, botId, name) => {
    await api(page, 'updateBot', { id: botId, mode: 'bypassPermissions' })
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    await api(page, 'send', { botId, text: 'Save and run the report.' })
    await expect.poll(async () => (await api<{ bot: { status: string } }>(page, 'updateBot', { id: botId })).bot.status).toBe('working')
    const { workflow } = await api<{ workflow: Workflow }>(page, 'workflowCall', {
      botId, name: 'save_workflow', arguments: { title: name, script: scriptOf(name, 'return args.input;'), triggers: [trigger('webhook')] },
    })
    await api(page, 'workflowCall', { botId, name: 'run_workflow', arguments: { id: workflow.id } })
    await expect(page.locator('.chat-notice', { hasText: `Save workflow: ${name}` })).toContainText('Triggers: Webhook')
    for (const action of ['Save', 'Run']) {
      await expect(page.locator('.chat-notice', { hasText: `${action} workflow: ${name}` })).toContainText('Approved')
    }
    await expect(page.locator('.permission-card')).toHaveCount(0)
    // A plain return is stored as a graph. Give this bot-owned workflow a dynamic step.
    await api(page, 'saveWorkflowScript', {
      id: workflow.id, baseRevision: workflow.revision,
      script: scriptOf(name, 'if (args.input) return await agent(args.input, {label:"Read"})\nreturn "ready"'),
    })
    const detail = await api<{ workflow: Workflow }>(page, 'workflow', { id: workflow.id })
    expect(detail.workflow).toMatchObject({ source: 'script', starterOwner: botId })
    await api(page, 'updateBot', { id: botId, hidden: true })
    await showWorkflow(page, name)
    await page.locator('.workflow-run-now').click()
    const review = page.locator('.workflow-review')
    await expect(review.locator('.choice-picker').first()).toHaveText(name)
    await expect(review.getByRole('button', { name: 'Allow once' })).toBeEnabled()
    await review.getByRole('button', { name: 'Cancel' }).click()
  }, (page, name) => steerBot(page, name, 60))
})

test('a dynamic script shows helper calls, branches and approval links without starting a run', async () => {
  await withBot(async (page, botId, name) => {
    const script = scriptOf(name, `const step = async (label) => { await agent("Check", { bot: ${JSON.stringify(botId)}, label: label }) }
await step("Plan")
if (!args.docs) {
  if (!args.light) await step("Simplify")
  await step("Walk")
}
if (args.ship) {
  await approval("Push " + args.input)
  await step("PR")
}
if (!args.docs) await step("Docs")
if (args.ship) {
  await step("Final")
  if (!args.ready) throw Error("Wait")
  await approval("Merge " + args.input)
  await step("Merge")
}
return "complete"`)
    const { workflow } = await api<{ workflow: Workflow }>(page, 'createWorkflow', { title: name, script })
    await showWorkflow(page, name)
    const canvas = page.locator('.workflows')
    await expect(canvas.locator('.kind-agent .workflow-source')).toHaveText([/Plan/, /Simplify/, /Walk/, /PR/, /Docs/, /Final/, /Merge/])
    await expect(canvas.locator('.kind-approval .workflow-source')).toHaveText([/Push/, /Merge/])
    await expect(canvas.locator('.kind-condition')).toHaveCount(6)
    await expect(canvas.locator('.workflow-node:not(.kind-trigger) .workflow-run')).toHaveCount(0)
    await expect(canvas.locator('.kind-trigger .workflow-run')).toHaveCount(1)
    await expect(canvas.locator('.workflow-tools')).toBeVisible()
    await page.getByRole('button', { name: 'Zoom to fit', exact: true }).click()
    await canvas.locator('.kind-approval .workflow-source').last().click()
    const editor = page.getByRole('textbox', { name: 'Script', exact: true })
    await expect(editor).toBeVisible()
    await expect(page.locator('.workflow-script .cm-lineNumbers')).toBeVisible()
    await expect.poll(() => editor.evaluate(() => window.getSelection()?.toString())).toContain('await approval("Merge "')
    await page.keyboard.press('Escape')
    const current = await api<{ workflow: { script: string; revision: number; graph: { nodes: Node[] } } }>(page, 'workflow', { id: workflow.id })
    expect(current.workflow.script).toBe(script)
    expect(current.workflow.revision).toBe(1)
    expect(current.workflow.graph.nodes).toHaveLength(1)
    expect((await api<{ runs: Run[] }>(page, 'workflowRuns', { id: workflow.id, limit: 1 })).runs).toEqual([])

    await canvas.locator('.kind-trigger').getByText('Webhook', { exact: true }).click()
    await expect.poll(async () => {
      const saved = await api<{ workflow: { graph: { nodes: Node[] }; script: string } }>(page, 'workflow', { id: workflow.id })
      return saved.workflow.graph.nodes.map((node) => [node.fields.trigger, node.at, saved.workflow.script === script])
    }).toEqual([['webhook', current.workflow.graph.nodes[0].at, true]])
    await expect(canvas.locator('.kind-agent .workflow-source')).toHaveCount(7)
    expect((await api<{ runs: Run[] }>(page, 'workflowRuns', { id: workflow.id, limit: 1 })).runs).toEqual([])
  })
})

test('soft wraps preserve tabs, Unicode and original lines across undo and cancel', async () => {
  await withBot(async (page, _bot, name) => {
    const script = scriptOf(name, `if (args.input) {
\tawait approval("${'長い行 · review '.repeat(70)}")
}
return args.input`)
    const { workflow } = await api<{ workflow: Workflow }>(page, 'createWorkflow', { title: name, script })
    await showWorkflow(page, name)
    await page.locator('.workflow-script-button').click()
    const editor = page.getByRole('textbox', { name: 'Script', exact: true })
    const lines = editor.locator('.cm-line')
    await expect(lines).toHaveCount(script.split('\n').length)
    expect((await lines.allTextContents()).join('\n')).toBe(script)
    expect(await lines.nth(3).evaluate((line) => line.clientHeight > 2 * parseFloat(getComputedStyle(line).lineHeight))).toBe(true)
    await editor.press('ControlOrMeta+a')
    await page.keyboard.insertText('temporary')
    await editor.press('ControlOrMeta+z')
    await expect.poll(async () => (await lines.allTextContents()).join('\n')).toBe(script)
    await editor.press('ControlOrMeta+a')
    await page.keyboard.insertText('discard')
    await page.locator('.workflow-script-dialog').getByRole('button', { name: 'Cancel', exact: true }).click()
    const result = await api<{ workflow: { script: string; revision: number } }>(page, 'workflow', { id: workflow.id })
    expect(result.workflow.script).toBe(script)
    expect(result.workflow.revision).toBe(1)
  })
})

test('saving an open script draft never replaces a newer workflow revision', async () => {
  await withBot(async (page, _bot, name) => {
    const script = scriptOf(name, 'return args.input')
    const { workflow } = await api<{ workflow: Workflow }>(page, 'createWorkflow', { title: name, script })
    await showWorkflow(page, name)
    await page.locator('.workflow-script-button').click()
    const editor = page.getByRole('textbox', { name: 'Script', exact: true })
    await editor.press('ControlOrMeta+a')
    await page.keyboard.insertText(scriptOf(name, 'return "draft"'))
    const newer = scriptOf(name, 'return "newer"')
    const other = await api<{ ok: boolean }>(page, 'saveWorkflowScript', { id: workflow.id, baseRevision: 1, script: newer })
    expect(other.ok).toBe(true)
    await page.locator('.workflow-script-dialog').getByRole('button', { name: 'Save', exact: true }).click()
    await expect(page.getByText('This workflow was edited somewhere else', { exact: true })).toBeVisible()
    const saved = await api<{ workflow: { script: string; revision: number } }>(page, 'workflow', { id: workflow.id })
    expect(saved.workflow.revision).toBe(2)
    expect(saved.workflow.script).toBe(newer)
    await expect(editor).toContainText('return "draft"')
    await page.locator('.workflow-script-dialog').getByRole('button', { name: 'Cancel', exact: true }).click()
  })
})

test('a script preview runs from its trigger and the focused canvas shortcut', async () => {
  await withBot(async (page, botId, name) => {
    const script = scriptOf(name, `if (!args.input) return "ready"
return await agent("Hello", {bot:${JSON.stringify(botId)}})`)
    const { workflow } = await api<{ workflow: Workflow }>(page, 'createWorkflow', { title: name, script })
    await showWorkflow(page, name)
    const canvas = page.locator('.workflow-viewport')
    const runs = async () => (await api<{ runs: Run[] }>(page, 'workflowRuns', { id: workflow.id, limit: 2 })).runs.map(run => run.status)
    await expect(canvas.locator('.workflow-source').first()).toBeVisible()
    await page.getByRole('button', { name: 'Zoom to fit', exact: true }).click()
    const approve = async (previous: string[]) => {
      const review = page.locator('.workflow-review')
      await review.locator('.choice-picker').first().click()
      await page.getByText(name, { exact: true }).last().click()
      await expect(review.getByRole('button', { name: 'Allow once' })).toBeEnabled()
      expect(await runs()).toEqual(previous)
      await review.getByRole('button', { name: 'Allow once' }).click()
      await expect(review).toHaveCount(0)
    }
    await canvas.locator('.kind-trigger .workflow-run').click()
    await approve([])
    await expect.poll(runs).toEqual(['done'])
    await canvas.focus()
    await page.keyboard.press('ControlOrMeta+Enter')
    await approve(['done'])
    await expect.poll(runs).toEqual(['done', 'done'])
  })
})

test('a rejected script stays editable for correction and saving', async () => {
  await withBot(async (page, _bot, name) => {
    const script = scriptOf(name, 'return args.input')
    const { workflow } = await api<{ workflow: Workflow }>(page, 'createWorkflow', { title: name, script })
    await showWorkflow(page, name)
    await page.locator('.workflow-script-button').click()
    const dialog = page.locator('.workflow-script-dialog')
    const editor = dialog.getByRole('textbox', { name: 'Script', exact: true })
    const save = dialog.getByRole('button', { name: 'Save', exact: true })
    await editor.press('ControlOrMeta+a')
    await page.keyboard.insertText(scriptOf(name, 'return ('))
    await save.click()
    await expect(dialog.locator('.dialog-text')).not.toHaveText('Script')
    await expect(editor).toContainText('return (')
    await editor.press('ControlOrMeta+a')
    const corrected = scriptOf(name, 'return "corrected"')
    await page.keyboard.insertText(corrected)
    await save.click()
    await expect(dialog).toBeHidden()
    const saved = await api<{ workflow: { script: string } }>(page, 'workflow', { id: workflow.id })
    expect(saved.workflow.script).toBe(corrected)
  })
})
