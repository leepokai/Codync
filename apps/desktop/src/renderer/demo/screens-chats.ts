import type { EntryData } from '@shared/models'
import type { WorkTask } from '@shared/work'
import { cwd, macBook, macMini, type DemoComputer, type SeedBot, type SeedEntry, type SeedThread } from './story'

// Three more bots on the MacBook Pro for the UI screenshots, whose chats hold what the website's story has no use for:
// files and long Markdown (Atlas), every card and line the host writes (Quill), a turn under way with work beside it
// (Pilot). The same words in every run, so nothing here is random or reads the clock.

/** The moment every screenshot is taken at. */
export const NOW = Date.UTC(2026, 5, 17, 9, 41)

const bots: SeedBot[] = [
  { id: 'atlas', name: 'Atlas', description: 'Keeps the docs', avatarColor: 'yellow', avatarShape: 'teardrop', backend: 'claude', model: 'opus', unread: 0 },
  { id: 'quill', name: 'Quill', description: 'Tries every card', avatarColor: 'red', avatarShape: 'wedge', backend: 'claude', model: 'sonnet', unread: 0,
    fallbacks: [{ backend: 'codex', model: null, modelOptions: {} }, { backend: 'claude', model: 'haiku', modelOptions: {} }] },
  { id: 'pilot', name: 'Pilot', description: 'Runs the long jobs', avatarColor: 'brown', avatarShape: 'pebble', backend: 'codex', model: null, status: 'working', activity: 'Running npm test', startedAt: NOW - 6 * 60_000, unread: 0 },
  // Two answer at once, and the one that was asked last sums up.
  { id: 'release', kind: 'group', members: ['scout', 'pacer', 'reviewer'], name: 'Release room', description: 'What is left before 1.4', avatarColor: 'gray', avatarShape: 'blob', backend: '', model: null, status: 'working', activity: 'Searching files…', startedAt: NOW - 40_000, unread: 0,
    answering: [
      { id: 'scout', name: 'Scout', bot: 'scout', working: true, sumsUp: false, activity: 'Searching files…', startedAt: NOW - 40_000 },
      { id: 'pacer', name: 'Pacer', bot: 'pacer', working: true, sumsUp: false, activity: 'Running npm test', startedAt: NOW - 38_000 },
      { id: 'reviewer', name: 'Reviewer', bot: 'reviewer', working: false, sumsUp: true },
    ] },
]

/** A file's id, a UUID as the host gives it: the phones read no other. */
const fileId = (number: number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`
const chart = { id: fileId(1), name: 'weekly-pace.png', size: 1075, sha256: '401de44e49461b05ecebbef1bd46e4e139b8febc16062de5428cb83b06441518' }
const table = { id: fileId(2), name: 'weekly-totals.csv', size: 57, sha256: '3cbb4e277ff5b13c6234effebad31995e08cd32966d0bdc2aa4ebd3f6d338284', preview: 'text' }

const user = (id: string, botId: string, at: number, text: string, more: EntryData = {}): SeedEntry => ({ id, botId, kind: 'user', at, data: { text, status: 'sent', ...more } })
const agent = (id: string, botId: string, at: number, text: string, more: EntryData = {}): SeedEntry => ({ id, botId, kind: 'agent', at, data: { text, final: true, author: botId, ...more } })
const notice = (id: string, botId: string, at: number, data: EntryData): SeedEntry => ({ id, botId, kind: 'notice', at, data: { style: 'info', text: '', author: botId, ...data } })

const guide = `# Weekly pace

Runs are grouped by **ISO week**, so a week belongs to the year of its Thursday. See [the format](https://example.com/pace).

## Fields

| Field | Unit | Example |
| --- | --- | ---: |
| \`distance\` | km | 42.1 |
| \`time\` | seconds | 12660 |
| \`pace\` | seconds per km | 300 |

### In code

\`\`\`js
const weeks = weeklyTotals(runs)
console.log(weeks['2026-W24'].distance)
\`\`\`

1. Read the runs.
2. Group them by week.
   - A bad date throws.
   - A week without runs is left out.
3. Sum each week.

> Weeks are in UTC, whatever the runner's own time zone.

---

That is the whole format.`

const atlas: SeedEntry[] = [
  user('a1', 'atlas', 50, 'Write up the pace format, with this chart.', { attachments: [chart, { id: fileId(3), name: 'notes.md', size: 2_140 }] }),
  agent('a2', 'atlas', 49, guide, { reactions: ['👍'], botReactions: [{ bot: 'scout', emoji: '🎉' }, { bot: 'relay', emoji: '🎉' }] }),
  agent('a3', 'atlas', 47, 'The chart as I drew it, and the numbers behind it.', { files: [chart, table, { id: fileId(4), name: 'pace-format.pdf', size: 184_320, sha256: 'a'.repeat(64), preview: 'pdf' }, { id: fileId(5), name: 'summary.mp3', size: 912_384, sha256: 'b'.repeat(64), playsInChat: true }] }),
  agent('a4', 'atlas', 45, 'And the page itself.', { artifact: { id: 'pace-report', title: 'Weekly pace report', updatedAt: 0 } }),
  user('a5', 'atlas', 12, 'Say what happens to a bad date.', { replyTo: { id: 'a2', author: 'atlas', text: 'A bad date throws.', part: true } }),
  agent('a6', 'atlas', 11, 'It throws a `RangeError` with the date in it.'),
  user('a7', 'atlas', 3, 'Add that to the page.', { status: 'failed' }),
]

const request = (id: string, at: number, data: Record<string, unknown>, text: string): SeedEntry => notice(id, 'quill', at, { text, connectionRequest: { botId: 'quill', status: 'pending', ...data } })
const permission = (id: string, at: number, data: EntryData): SeedEntry => ({
  id, botId: 'quill', kind: 'permission', at,
  data: { cwd, status: 'pending', author: 'quill', options: [{ optionId: 'allow', name: 'Allow once', kind: 'allow_once' }, { optionId: 'always', name: 'Always allow', kind: 'allow_always' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }], ...data },
})

const quill: SeedEntry[] = [
  user('q1', 'quill', 59, 'Show me every card you have.'),
  notice('q2', 'quill', 58, { decision: true, status: 'pending', question: 'Which week should the chart start from?', choices: ['This week', 'The first run', 'Twelve weeks ago'], recommended: 2 }),
  notice('q3', 'quill', 57, { decision: true, status: 'answered', question: 'Kilometers or miles?', choices: ['Kilometers', 'Miles'], selected: 'Kilometers' }),
  permission('q4', 56, { title: 'npm install chart-lib', toolKind: 'execute', command: 'npm install chart-lib && npm run build -- --mode production', detail: 'Adds the chart library the page needs.' }),
  permission('q5', 55, { title: 'Create issue', toolKind: 'other', tool: { server: 'linear', name: 'create_issue', title: 'Create issue', icon: 'mcp' }, input: { title: 'Weekly chart is empty in January', team: 'Pace', labels: ['bug', 'chart'] } }),
  permission('q6', 54, { title: 'Edit src/pace.js', toolKind: 'edit', status: 'answered', selected: 'allow' }),
  request('q7', 53, { kind: 'connector', title: 'GitHub', connectorId: 'github' }, 'To open the pull request for you.'),
  request('q8', 52, { kind: 'login', title: 'Staging', site: 'staging.example.com' }, 'To check the page as a signed-in runner.'),
  request('q9', 51, { kind: 'folderTrust', title: 'Trust this folder?', backend: 'codex', folder: cwd }, 'Codex only starts in folders you trust.'),
  notice('q10', 'quill', 50, { agentSwitch: { label: 'Usage limit', from: 'claude', to: 'codex', fromName: 'Claude Code', toName: 'Codex', back: false, reason: 'usageLimit', resetsAt: null, carried: null } }),
  notice('q11', 'quill', 49, { agentSwitch: { from: 'codex', to: 'claude', fromName: 'Codex', toName: 'Claude Code', back: false, reason: null, resetsAt: null, carried: 'We were choosing where the chart starts.', manual: true, state: 'handedOff' } }),
  notice('q12', 'quill', 48, { modelFallback: { agent: 'claude', from: 'Opus', to: 'Sonnet' } }),
  notice('q13', 'quill', 47, { style: 'error', text: 'Claude Code is out of usage until this evening.', addFallback: true }),
  notice('q14', 'quill', 46, { text: 'Paused near the usage limit.', continueChain: true }),
  notice('q15', 'quill', 45, { text: 'Routine · Release check', routineId: 'release-check', runId: 'run-3' }),
  notice('q16', 'quill', 44, { text: 'Planning · Offline sync', planThread: { id: 'task-thread-plan-sync', title: 'Offline sync' } }),
  notice('q17', 'quill', 43, { text: 'Voice call', callSeconds: 96, call: 'call-1', transcript: [] }),
  notice('q18', 'quill', 42, { text: 'New session', newSession: true }),
  notice('q19', 'quill', 41, { text: 'Summarizing this conversation no longer frees enough room, so your next message starts a fresh one carrying this summary.', handoff: { status: 'draft', reason: 'full', text: 'We are building the weekly chart. The chart starts twelve weeks ago, in kilometers.' } }),
]

const tool = (id: string, at: number, title: string, data: EntryData): SeedEntry => ({ id, botId: 'pilot', kind: 'tool', at, data: { title, status: 'completed', author: 'pilot', ...data } })
const pilot: SeedEntry[] = [
  user('w1', 'pilot', 6, 'Run the whole suite and fix what fails.'),
  { id: 'w2', botId: 'pilot', kind: 'thought', at: 6, data: { text: 'The sync test failed last night, so I start there.', author: 'pilot' } },
  tool('w3', 5, 'Read test/sync.test.js', { toolKind: 'read' }),
  { id: 'w4', botId: 'pilot', kind: 'plan', at: 5, data: { author: 'pilot', entries: [{ content: 'Run the suite', status: 'completed', priority: 'medium' }, { content: 'Fix the sync test', status: 'in_progress', priority: 'medium' }, { content: 'Run it again', status: 'pending', priority: 'medium' }] } },
  tool('w5', 4, 'npm test', { toolKind: 'execute', command: 'npm test', status: 'in_progress' }),
  user('w6', 'pilot', 2, 'Then tag the release.', { status: 'queued' }),
  user('w7', 'pilot', 1, 'And tell Relay.', { status: 'queued' }),
]

const work = (id: string, title: string, at: number, more: Partial<WorkTask>): SeedThread => ({ id, botId: 'pilot', title, status: 'working', at, ran: 0, origin: 'user', said: [{ kind: 'user', text: title }], row: more })
const threads: SeedThread[] = [
  work('thread-flaky', 'Fix the flaky sync test', 12, { activity: 'Editing sync/queue.js', phase: 'turn', worktree: { branch: 'fix/flaky-sync', path: '/Users/demo/code/pace-flaky-sync' }, folder: '/Users/demo/code/pace-flaky-sync', runsOn: 'codex', pr: { number: 128, url: 'https://example.com/pace/pull/128', state: 'open', checks: 'pending', review: 'reviewRequired' }, context: { used: 84_000, size: 200_000 } }),
  work('thread-deploy', 'Deploy the staging build', 9, { status: 'needsYou', activity: 'Needs approval: npm run deploy', phase: 'awaiting', awaiting: 'user', dot: 'needsYou', runsOn: 'claude' }),
  work('thread-watch', 'Watch the error rate', 30, { activity: 'Waiting for the deploy', phase: 'background', runsOn: 'codex', background: [{ id: 'bg-1', name: 'Error rate monitor', activity: 'Every 5 minutes', startedAt: 0 }] }),
]

const release: SeedEntry[] = [user('rr1', 'release', 1, '@Scout @Pacer @Reviewer What is left before 1.4?')]

/** The demo's two computers, with these bots on the first. */
export const computers: [DemoComputer, DemoComputer] = [
  { ...macBook, bots: [...macBook.bots, ...bots], entries: [...macBook.entries, ...atlas, ...quill, ...pilot, ...release], threads: [...(macBook.threads ?? []), ...threads] },
  macMini,
]

/** The bytes of a file in these chats, as the host reads it out. */
export const files: Record<string, string> = {
  [chart.id]: 'iVBORw0KGgoAAAANSUhEUgAAAeAAAAEYCAIAAAALd7K2AAAD+klEQVR4Ae3Bwa0TBwAFwMfT3tyROwLRgCtwAxF05I4Wccwp90Txogd/Zj6dP34GgD0NAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQjAH+E++PM9V7PW36VBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWDSEWDA/XHmeq/nLfw+GgAmNQBMagCY1AAwqQFgUgPApAaASUcA/oX748z1Xs9b+EcDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApCPwv90fZ673et4CH0kDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApCPwAdwfZ673et4C79MAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkIx/e/XHmeq/nLQD/RQPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADDpCPPujzPXez1vAZY0AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApCMXuz/OXO/1vAXgz9IAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAw6dP542fe4fu3vwJA8vnL17zDkTf5/OVrAHifBoBJDQCTGgAmNQBMagCY1AAwqQFgUgPApAaASQ0AkxoAJjUATGoAmNQAMKkBYFIDwKQGgEkNAJMaACY1AExqAJjUADCpAWBSA8CkBoBJDQCTGgAmNQBMagCY1AAw6W9bliRGO3U2jAAAAABJRU5ErkJggg==',
  [table.id]: 'd2VlayxkaXN0YW5jZSx0aW1lCjIwMjYtVzIzLDQyLjEsMzozMQoyMDI2LVcyNCwzOC42LDM6MTIK',
}

/** The artifact's page, and its SHA-256, which the app checks. */
export const REPORT_SHA = '0674543c814117d21154afef1cbcb86230f2dd32a2ecb2199cf357df1c75d611'
export const report = '<!doctype html><title>Weekly pace report</title><body style="margin:0;font:16px sans-serif;color-scheme:light dark;background:Canvas;color:CanvasText"><main style="padding:32px"><h1 style="margin:0 0 12px;font-size:28px">Weekly pace report</h1><p>42.1 km in week 23, 38.6 km in week 24.</p><div style="display:flex;gap:12px;align-items:flex-end;height:120px"><i style="background:#2f6fed;width:48px;height:90px"></i><i style="background:#2f6fed;width:48px;height:112px"></i><i style="background:#2f6fed;width:48px;height:100px"></i></div></main></body>'
