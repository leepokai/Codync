import type { LibraryItem } from '@shared/artifacts'
import type { RoutineListing } from '../views/routines/routine'
import type { RunSummary, WorkflowDetail, WorkflowSummary } from '../views/workflows/workflow'
import { macBook, type DemoComputer } from './story'

// What the UI screenshots show beyond the website's demo: a page the demo leaves empty is drawn with something on it
// (docs/guides/ui-screenshots.md). Read-only, and on the MacBook Pro only, so an empty page is pictured too.

/** The moment every screenshot is taken at. */
export const NOW = Date.UTC(2026, 5, 17, 9, 41)
/** The version every screenshot says it runs, so a release changes none of them. */
export const VERSION = '9.0.0'

/** What a host of today can do that the website's demo leaves out, so its pages show every control. */
export const hello = {
  workflows: true, startThread: true, threadsWithoutBot: true, workflowThreads: true, threadLogins: true, threadFiles: true, routineFolder: true, threadModel: true, threadAgent: true, threadFollow: true,
  threadOptions: true, renameThreads: true, routineRunsTalk: true, chatModel: true, notificationLevels: true, credentialsReset: true, mcpAccess: true,
}

const minutes = (now: number, ago: number) => now - ago * 60_000

function routines(now: number): RoutineListing {
  const routine = { enabled: true, createdAt: minutes(now, 20_000), updatedAt: minutes(now, 9_000) }
  return {
    routines: [
      { ...routine, id: 'nightly', botId: 'scout', name: 'Nightly test run', instruction: 'Run the full e2e suite on main and tell me what fails.', triggers: [{ type: 'cron', expression: '0 4 * * *', timeZone: 'UTC' }], triggerDescriptions: ['Every day at 4:00 AM'], nextRunAt: now + 18 * 3_600_000 },
      { ...routine, id: 'release-check', botId: 'scout', name: 'Release check', instruction: 'When a release is tagged, check the build and the notes.', triggers: [{ type: 'webhook', source: 'github', event: 'release' }], triggerDescriptions: ['When a GitHub release is published'], enabled: false },
    ],
    runs: [
      { id: 'run-1', routineId: 'nightly', botId: 'scout', status: 'failed', createdAt: minutes(now, 300), finishedAt: minutes(now, 293), detail: '1 test failed: sync › uploads a run recorded offline' },
      { id: 'run-2', routineId: 'nightly', botId: 'scout', status: 'completed', createdAt: minutes(now, 1_740), finishedAt: minutes(now, 1_733) },
    ],
    followUps: [{ id: 'follow-1', botId: 'scout', at: now + 45 * 60_000, note: 'Check that the chart shipped.', createdAt: minutes(now, 15) }],
  }
}

function workflows(now: number): WorkflowDetail[] {
  const review: WorkflowDetail = {
    id: 'flow-release', title: 'Weekly release', revision: 4, enabled: true, createdAt: minutes(now, 30_000), updatedAt: minutes(now, 400), editMode: 'outline', webhooks: [], phases: [],
    running: 'approval', lastRun: { number: 11, status: 'done', endedAt: minutes(now, 10_000) },
    graph: {
      nodes: [
        { id: 'start', kind: 'trigger', at: { x: 80, y: 160 }, locked: false, fields: { trigger: 'schedule' }, schedule: { type: 'cron', expression: '0 9 * * 1', timeZone: 'UTC' } },
        { id: 'notes', kind: 'agent', at: { x: 440, y: 140 }, locked: false, fields: { botId: 'relay', task: 'Write the notes from what changed since the last release.' } },
        { id: 'tests', kind: 'condition', at: { x: 860, y: 150 }, locked: false, fields: { op: 'contains', value: 'all tests pass' } },
        { id: 'ship', kind: 'approval', at: { x: 1260, y: 60 }, locked: false, fields: { question: 'Ship it?' } },
        { id: 'told', kind: 'output', at: { x: 1260, y: 300 }, locked: false, fields: { target: 'chat', botId: 'scout' } },
      ],
      edges: [
        { id: 'start>notes:text', from: 'start', to: 'notes', type: 'text' },
        { id: 'notes>tests:text', from: 'notes', to: 'tests', type: 'text' },
        { id: 'tests.yes>ship:text', from: 'tests', to: 'ship', type: 'text', branch: 'yes' },
        { id: 'tests.no>told:text', from: 'tests', to: 'told', type: 'text', branch: 'no' },
      ],
      strokes: [],
    },
  }
  const triage: WorkflowDetail = {
    ...review, id: 'flow-triage', title: 'Triage new issues', revision: 1, enabled: false, running: null, lastRun: null,
    graph: { nodes: review.graph.nodes.slice(0, 2), edges: review.graph.edges.slice(0, 1), strokes: [] },
  }
  return [review, triage]
}

const runs = (now: number): RunSummary[] => [
  { id: 'flow-run-12', number: 12, source: 'schedule', status: 'approval', startedAt: minutes(now, 41) },
  { id: 'flow-run-11', number: 11, source: 'manual', status: 'done', startedAt: minutes(now, 10_004), endedAt: minutes(now, 10_000) },
]

const library = (now: number): LibraryItem[] => [
  { kind: 'artifact', at: minutes(now, 30), artifact: { id: 'pace-report', botId: 'scout', title: 'Weekly pace report', size: 18_420, sha256: '', createdAt: minutes(now, 30), updatedAt: minutes(now, 30) } },
  { kind: 'file', at: minutes(now, 1_500), entryId: 's6', file: { id: 'file-csv', name: 'weekly-totals.csv', size: 2_304, sha256: '' } },
]

/** `computer`'s answer to a method the website's demo leaves empty; null where the demo's own stands. */
export function answer(computer: DemoComputer, method: string, body: Record<string, unknown>, now = Date.now()): object | null {
  // By id: `ui-story.mjs` loads story.ts a second time, so its MacBook is another object.
  if (computer.id !== macBook.id) return null
  switch (method) {
    case 'routines':
      return body.botId === 'scout' || !body.botId ? routines(now) : null
    case 'library':
      return body.botId === 'scout' ? { items: library(now) } : null
    case 'workflows':
      return { workflows: workflows(now).map(({ graph: _, webhooks: _w, phases: _p, ...summary }): WorkflowSummary => summary) }
    case 'workflow':
      return { workflow: workflows(now).find((workflow) => workflow.id === body.id) }
    case 'workflowRuns':
      return { runs: body.id === 'flow-release' ? runs(now) : [], hasMore: false }
    default:
      return null
  }
}
