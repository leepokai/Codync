// A failed Claude observation in the test host exercises the reader without starting an agent.
import { randomUUID } from 'node:crypto'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { home, leavingNothing } from './setup-host.mjs'

const id = randomUUID()
const db = new DatabaseSync(join(home, 'codync.db'), { timeout: 10_000 })
const now = Date.now()
const steps = {
  phase: { type: 'workflow_phase', index: 0, title: 'Verify changes' },
  agent: { type: 'workflow_agent', index: 0, phaseIndex: 0, label: 'Check examples', state: 'failed', model: 'sonnet' },
}
db.prepare(`INSERT INTO native_workflow_runs(id,bot_id,task,title,started,ended,status,steps)
  VALUES(?,?,?,'Review examples',?,?,'failed',?)`).run(id, id, id, now - 5000, now, JSON.stringify(steps))
leavingNothing(async () => {
  db.prepare('DELETE FROM native_workflow_runs WHERE id=?').run(id)
  db.close()
})
console.log('ready')
// Keep the fixture until Maestro sends SIGTERM.
setInterval(() => {}, 1 << 30)
