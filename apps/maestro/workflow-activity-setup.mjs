// The same scripted agent step in a run and on its own, finished before the phone opens either.
import { resolve } from 'node:path'
import { api, leavingNothing } from './setup-host.mjs'
import { until } from '../../tools/until.mjs'
import { fixtureCommand } from '../desktop/e2e/fixture-command.ts'

const fixture = resolve(import.meta.dirname, '../../host/tests/fixtures/mode_agent.py')
const title = 'Activity' + Date.now()
const { bot } = await api('createBot', {
  name: title, backend: 'custom', command: fixtureCommand(fixture) + ' --brief', connectors: [], skills: [], notify: false,
})
let id
leavingNothing(async () => {
  try {
    if (id) await api('deleteWorkflow', { id })
  } finally {
    await api('deleteBot', { botId: bot.id })
  }
})
const { workflow } = await api('createWorkflow', { title })
id = workflow.id
const graph = {
  nodes: [
    { id: 't', kind: 'trigger', at: { x: 80, y: 80 }, fields: { trigger: 'manual' } },
    { id: 'a', kind: 'agent', at: { x: 480, y: 80 }, fields: { botId: bot.id, task: 'Check examples' } },
  ],
  edges: [{ id: 't>a:text', from: 't', to: 'a', type: 'text' }],
}
await api('saveWorkflowGraph', { id, baseRevision: workflow.revision, graph })
const { run } = await api('startWorkflowRun', { id, requestId: title, input: 'Run sample' })
await until(async () => (await api('workflowRun', { runId: run.id })).run.status === 'done', { timeout: 30000, what: 'completed run' })
const { step } = await api('runWorkflowStep', { id, nodeId: 'a', requestId: title + '-solo' })
await until(async () => (await api('workflowStep', { stepId: step.id })).step.status === 'done', { timeout: 30000, what: 'completed step' })
const { computerId } = await api('hello')
console.log(`-e TITLE=${title} -e SOLO=codync-dev://bot/workflow?scope=local&computer=${computerId}&workflow=${id}&step=${step.id}`)
// Keep both transcripts until the runner sends SIGTERM.
setInterval(() => {}, 1 << 30)
