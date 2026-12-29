import type { Artifact, LibraryItem } from '@shared/artifacts'
import type { Backend, BrowserFrame, Entry } from '@shared/models'
import type { MemoryView } from '../store/memory-store'
import { NOTE_CAP } from '../views/bots/memory-edits'
import { emptyDraft, type RoutineListing, type RoutineSchedulePreview } from '../views/routines/routine'
import type { RunDetail, RunSummary, WorkflowDetail, WorkflowStep, WorkflowSummary } from '../views/workflows/workflow'
import { computers, files, report, REPORT_SHA, TEST_RUNS } from './screens-chats'
import type { DemoComputer } from './story'

export { computers, NOW } from './screens-chats'

// What the UI screenshots show beyond the website's demo: a page the demo leaves empty is drawn with something on it
// (docs/guides/ui-screenshots.md). Read-only, and on the MacBook Pro only, so an empty page is pictured too.

/** The version every screenshot says it runs, so a release changes none of them. */
export const VERSION = '9.0.0'

/** Its agents with their logos and more than one login each, and one that isn't installed. */
const backends: Backend[] = [
  {
    id: 'claude', name: 'Claude Code', registry: 'claude-acp', description: 'Anthropic\'s coding agent', available: true, installed: true, signedIn: true, agentMcp: true, command: 'claude', installHint: '',
    defaultLoginProfile: { name: null, email: 'sam@example.com' }, loginProfileSignIn: 'terminal', loginKeys: ['ANTHROPIC_API_KEY'],
    loginProfiles: [
      { id: 'work', kind: 'account', name: 'Work', label: 'Work', email: 'sam@pace.example.com', signedIn: true },
      { id: 'key', kind: 'apiKey', name: 'API key', signedIn: false, vars: ['ANTHROPIC_API_KEY'] },
    ],
  },
  { id: 'codex', name: 'Codex', registry: 'codex-acp', description: 'OpenAI\'s coding agent', available: true, installed: true, signedIn: true, agentMcp: true, command: 'codex', installHint: '', loginProfileSignIn: 'terminal', loginProfiles: [] },
  { id: 'gemini', name: 'Gemini CLI', registry: 'gemini', description: 'Google\'s coding agent', available: false, installed: false, curated: true, canInstall: true, command: 'gemini', installHint: '' },
]

/** What a host of today can do that the website's demo leaves out, so its pages show every control. */
export const hello = {
  backends,
  workflows: true, startThread: true, threadsWithoutBot: true, workflowThreads: true, threadLogins: true, threadFiles: true, routineFolder: true, threadModel: true, threadAgent: true, threadFollow: true,
  threadOptions: true, renameThreads: true, routineRunsTalk: true, chatModel: true, notificationLevels: true, credentialsReset: true, mcpAccess: true,
  browser: { supported: true, setup: { state: 'ready' }, open: [{ botId: 'thread-flaky', site: 'ci.pace.example.com', control: 'bot', asks: false }] },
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

/** Every schedule reads as Monday's: the Weekly release starts on it. */
const schedule = (now: number): RoutineSchedulePreview => ({
  draft: { ...emptyDraft(), calendarStyle: 'weekly', zone: 'UTC', expression: '0 9 * * 1' },
  triggers: [{ type: 'cron', expression: '0 9 * * 1', timeZone: 'UTC' }],
  summary: 'Every Monday at 9:00 AM',
  nextRunAt: now + 5 * 86_400_000,
})

/** The run waiting for the user: its first two steps done, the approval asking. */
function run(now: number): RunDetail {
  const step = (nodeId: string, kind: string, title: string, more: Partial<WorkflowStep>): WorkflowStep => ({ id: `step-${nodeId}`, nodeId, kind, title, attempt: 1, requestId: '', status: 'done', input: '', passes: 1, truncated: false, startedAt: minutes(now, 41), endedAt: minutes(now, 38), ...more })
  return {
    ...runs(now)[0]!, graph: workflows(now)[0]!.graph,
    steps: [
      step('notes', 'agent', 'Relay', { botId: 'relay', output: 'Weekly totals first, then the New Year week fix. All tests pass.' }),
      step('tests', 'condition', 'Condition', { branch: 'yes' }),
      step('ship', 'approval', 'Ship it?', { status: 'approval', input: 'Weekly totals first, then the New Year week fix. All tests pass.', endedAt: null }),
    ],
  }
}

const runs = (now: number): RunSummary[] => [
  { id: 'flow-run-12', number: 12, source: 'schedule', status: 'approval', startedAt: minutes(now, 41) },
  { id: 'flow-run-11', number: 11, source: 'manual', status: 'done', startedAt: minutes(now, 10_004), endedAt: minutes(now, 10_000) },
]

const artifact = (now: number): Artifact => ({ id: 'pace-report', botId: 'atlas', title: 'Weekly pace report', size: 18_420, sha256: '', createdAt: minutes(now, 45), updatedAt: minutes(now, 45), entryId: 'a4' })

const library = (now: number): LibraryItem[] => [
  { kind: 'artifact', at: minutes(now, 45), artifact: artifact(now) },
  { kind: 'file', at: minutes(now, 1_500), entryId: 's6', file: { id: 'file-csv', name: 'weekly-totals.csv', size: 2_304, sha256: '' } },
]

/** Quill's memory: what every bot shares, its own notes, and dreams, the last of which failed. */
function memory(now: number): MemoryView {
  const file = { bot: 'quill', hash: 'demo', deleted: false, updatedAt: minutes(now, 2_000) }
  return {
    shared: true, yours: { used: 212, cap: 400 }, bot: { used: 1_130, cap: 1_200 }, projectMemory: null, memoryRev: 1,
    files: {
      yours: { files: [{ ...file, bot: null, name: 'health/running.md', description: 'How the user trains; read before planning a week', tokens: 180 }], folder: '' },
      bot: { files: [{ ...file, name: 'pace/decisions.md', description: 'Why the chart starts twelve weeks ago; read before changing it', tokens: 2_140 }, { ...file, name: 'release.md', description: 'Release steps and where the checklist lives', tokens: 96 }], folder: '' },
    },
    dreams: [
      { id: 2, at: minutes(now, 700), undone: false, added: [{ id: 11, text: 'The chart starts twelve weeks ago, in kilometers.' }], archived: [{ id: 4, text: 'The chart starts at the first run.' }], files: [{ name: 'pace/decisions.md', shared: false, version: 3 }] },
      { id: 1, at: minutes(now, 3_200), undone: true, added: [{ id: 7, text: 'Runs are kept in UTC.' }], archived: [] },
    ],
    dreamFailure: { at: minutes(now, 60), error: 'Claude Code is out of usage until this evening.', failures: 2 },
  }
}

/** What the user and Quill said on their voice call. */
function called(now: number): Entry[] {
  const said = (seq: number, kind: Entry['kind'], text: string, more: Entry['data'] = {}): Entry =>
    ({ id: `call-1-${seq}`, botId: 'quill', kind, seq, rev: seq, turn: 1, data: { text, call: 'call-1', ...more }, createdAt: minutes(now, 44) + seq, updatedAt: minutes(now, 44) + seq })
  return [said(1, 'user', 'Where does the chart start?'), said(2, 'agent', 'Twelve weeks ago, in kilometers.', { final: true })]
}

/** Pilot's browser, which stands still: its picture comes once, to who hasn't seen it. */
const frame = (after: unknown): BrowserFrame => ({
  open: true, number: 1, control: 'bot', url: 'https://ci.pace.example.com/runs', dialog: null,
  ...(after === 0 ? { picture: { jpeg: TEST_RUNS, width: 1280, height: 720 } } : {}),
})

/** `computer`'s answer to a method the website's demo leaves empty; null where the demo's own stands. */
export function answer(computer: DemoComputer, method: string, body: Record<string, unknown>, now = Date.now()): object | null {
  if (method === 'routineSchedule') return schedule(now)
  if (method === 'startCall') return { instructions: '', tools: [] }
  if (computer.id !== computers[0].id) return null
  switch (method) {
    case 'readUpload':
    case 'readFile': {
      const data = files[String(body.fileId ?? body.uploadId)] ?? btoa('A made-up file.')
      return { data, size: atob(data).length }
    }
    case 'readArtifact':
      return { data: btoa(report), size: report.length, artifact: { ...artifact(now), size: report.length, sha256: REPORT_SHA } }
    case 'memory': {
      if (body.botId !== 'quill') return null
      const view = memory(now)
      // The desktop knows how long a note should be, the phones read it here.
      return { ...view, files: { ...view.files, cap: NOTE_CAP } }
    }
    case 'callEntries':
      return { entries: called(now) }
    case 'credentialStatus':
      return { provider: 'Keychain', onePasswordConnected: false }
    case 'routineWebhook':
      return { url: `https://codync.example.com/v1/hooks/macbook/${String(body.id)}`, needsAccount: false, localUrl: `http://127.0.0.1:19222/hooks/routines/${String(body.id)}`, key: 'made-up-key', connected: true }
    case 'routines':
      return body.botId === 'scout' || !body.botId ? routines(now) : null
    case 'library':
      return body.botId === 'scout' ? { items: library(now) } : null
    case 'browserFrame':
      return body.botId === 'thread-flaky' ? frame(body.after) : { open: false }
    case 'workflows':
      return { workflows: workflows(now).map(({ graph: _, webhooks: _w, phases: _p, ...summary }): WorkflowSummary => summary) }
    case 'workflow':
      return { workflow: workflows(now).find((workflow) => workflow.id === body.id) }
    case 'workflowRun':
      return { run: run(now) }
    case 'workflowRuns':
      return { runs: body.id === 'flow-release' ? runs(now) : [], hasMore: false }
    default:
      return null
  }
}
