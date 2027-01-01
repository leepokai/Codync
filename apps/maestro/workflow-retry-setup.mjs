// The first attempt fails. Only a successful retry reaches the approval.
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from '../desktop/e2e/fixture-command.ts'
import { until } from '../../tools/until.mjs'
import { api, home, leavingNothing } from './setup-host.mjs'

const title = 'Retry' + Date.now()
const command = fixtureCommand(resolve(import.meta.dirname, '../../host/tests/fixtures/relay_agent.py')) + ' retry'
const { bot } = await api('createBot', { name: title, backend: 'custom', command, connectors: [], skills: [], notify: false })
let id
leavingNothing(async () => {
  try {
    if (id) await api('deleteWorkflow', { id })
  } finally {
    await api('deleteBot', { botId: bot.id })
  }
})
writeFileSync(join(home, 'bots', bot.id, 'workspace', 'retry.error_once.json'), JSON.stringify({ code: -32603, message: 'Check failed' }))
const script = `export const meta = {name: "${title}"}
const answer = await agent("Check", {bot:"${bot.id}", required:true})
await approval("Finish?")
return answer`
const { workflow } = await api('createWorkflow', { title, script })
id = workflow.id
const { run } = await api('startWorkflowRun', { id, requestId: title })
await until(async () => (await api('workflowRun', { runId: run.id })).run.status === 'failed', { timeout: 30000, what: 'first attempt failed' })
console.log(`-e TITLE=${title}`)
setInterval(() => {}, 1 << 30)
