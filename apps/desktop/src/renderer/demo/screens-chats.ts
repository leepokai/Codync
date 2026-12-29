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

/** The page Pilot has open while it fixes the flaky test: a list of test runs, 1280 by 720. */
export const TEST_RUNS = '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j60un29rfajClho5hjUgySSlxtwc8c4+leo0UXFY8t1iNW1KcaxprsCf3c1sCCw7E9QTip9G03VB4e1GF43CyqfJjb73Q5wPfivS6KLhY82sJdRPhl7CKwLyW5+ZJlOHViSdo4ORxXOyWX2qWH+x7K5t7oEbs52A+oJ5HPqa9rop3Cw1AwRQ5ywAyfenUUVIwooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigD//V9UooooAKKKQnAzQAtFR7z6Ubz6UCuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySio959KN59KAuSUVHvPpRvPpQFySikByM0tAwooooA//W9UooooAKRvumlpG+6aAIaKKy9auZrTS57mBtjoBhsZxlgOhpEmpRXKQ6q0d4I47o3kYikkkDIEKhBkYOBnPTFalxrENvEJWjYgwG4wMZwMcfXmnYDXorPtL83M8lvLC0MiKr4Yg5Vs4PBPpyKpXGpTHU7e1tgPJ83y5WPdtpbaPpjn8qVgN2isiO7vDq0tpMqLEsPmJg5J+bGScDH0rL0fV7m8u4opZA4ljZ2XZs2EEDCt/GPcZ9adgOroorFm1pYZZ1NvI0Vs4WWQEYG4A5xnJxnmkBtUVjvrCR3q2kkTKHk8pWLLkse+3O7b71DFr0Mscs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jkVSuNSmOp29tbY8kSmOVj3baTtH0xyfwpWA3qKxRe3aapNBcBBDHAZVCnJOGxkkgYPtVHSNTubueEzy8TozhGjKDjn9238WO+fqKdgOooorEn1kwyzj7O7RWzhZZARgZAOQOpxnmkBt0VjPrKx3y2ckWA8gjViy7iT0Ozrt96hh1+OVJZvJby4ldsqwZvk7Mo5UntmnYDforBGvRi2NxJFjLKiYdWVi3T5s4GO+elEeupPiKCEyXBcp5aspHygMTv6YwRRYDeorM0i5mu7Rpp8hvNkXBxkBWIA49K06QBRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQBMv3RS0i/dFLTKCiiigD//1fVKKKKACkb7ppaRvumgCGql9aLfWr2rsVD45HXgg/0q3RSJKN5YR3k0UsjEeWHXA7iRdpFZv9g7kKT3LyfufIXIUYXIPbvxXQUUXAqraqt494GO541jx2wpJz+tU5tE06aeO48pVZJPMOAPmOD1/E5rWooAqGzja8a8YklovKK9sZzVO00n7NLEzztKlupWFSANoIxyRyeOBWvRRcArnf7JuLi5vPOlaOCaVSUAB3qFXv1GSMGuiooAwDoQE3mpOygTeeBtXO7OcFupHp6Uo0PM3nSXLllVlRgArjd3LDlsds1vUU7gc/8A8I/G2+SSXMzMjB1RVAKZwdo4OcnOalGjlNksdwy3CMzCQKuMMMFdvTGB+dbdFFwKdjZixt/IDtJlmcs2Mkscnp9auUUUgCiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigCZfuilpF+6KWmUFFFFAH//1vVKKKKACgjPFFFADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FADdi0bFp1FAABjiiiigAooooA//1/VKKKKACsbxBPNbaPcTwOUdVGGHUfMK2awfE/8AyArr/dH/AKEKcd0J7Hl39va1/wA/cv50f29rX/P3L+dZNFddkc92a39va1/z9y/nR/b2tf8AP3L+dWW0BxM1ol1C1wBnygWDHjdgZXGce9YflS9Njcjd0PT1+nvSVh6mn/b2tf8AP3L+dH9va1/z9y/nWe1vcInmPG6p03FSB+dJFBPOSII2kI5O0E4/KnZCuzR/t7Wv+fuX86P7e1r/AJ+5fzrOSCeUExxswXg4UnH1xSi3uDG0ojcovBbacD6miyC7ND+3ta/5+5fzo/t7Wv8An7l/OqjWU4ZViUy7lVvkVjjcM46daqkFSVYYI4INFkF2av8Ab2tf8/cv513ng2+vL2G5a7laUqygbjnGQa8tr0jwH/qLv/fX+RqKiXKXB6ne0UUVzGwUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAFFFFABRRRQAUUUUAf//Q9UooooAKwfE//ICuv90f+hCt6sHxP/yArr/dH/oQpx3QnseMUUUV2HMdqdbt21pwTCLZ1K+cEw4ymM7gN3XioI57Iol21yilbE2/l87t+0j0xj3rkaKnlK5jq7vVIpjexGfdE9tGka5ONy7cgD161HolxawWrGSZUcTKxV2ZRtA+8NnLHPbOK5iijl0sHMeixSCe9t2s7nyo/tUjEDdiXcwIxgYPHBz0qvbXlgiKrXCYKTId7sCrOW4CAbcc53HNcZDfXlvE0EEzoj9VUkA1Vpcg+Y6y71SNNPeO0nxIUt1+UkH5FO7n2OKxtaniudUnngYOjkEEd+Bn9azKKpRsJu4V6R4D/wBRd/76/wAjXm9ekeA/9Rd/76/yNTU+EcNzvaKKK5TcKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKAP/R9UooooAKrXlpDfWz2lwCY5BggHHfPWrNFAHMf8Ifof8Azzf/AL7aj/hD9D/55v8A99tXT0VXO+4uVHMf8Ifof/PN/wDvtqP+EP0P/nm//fbV09FHO+4cqOY/4Q/Q/wDnm/8A321H/CH6H/zzf/vtq6eijnfcOVHMf8Ifof8Azzf/AL7aj/hD9D/55v8A99tXT0Uc77hyo5j/AIQ/Q/8Anm//AH21H/CH6H/zzf8A77aunoo533DlRzH/AAh+h/8APN/++2rV03SbLSldLJSokILZJPT61pUUnJvcLIKKKKQwooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooA//S9UooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooA//9P1SiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigD//1PVKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKAP//V9UooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooA//9k='

/** The artifact's page, and its SHA-256, which the app checks. */
export const REPORT_SHA = '0674543c814117d21154afef1cbcb86230f2dd32a2ecb2199cf357df1c75d611'
export const report = '<!doctype html><title>Weekly pace report</title><body style="margin:0;font:16px sans-serif;color-scheme:light dark;background:Canvas;color:CanvasText"><main style="padding:32px"><h1 style="margin:0 0 12px;font-size:28px">Weekly pace report</h1><p>42.1 km in week 23, 38.6 km in week 24.</p><div style="display:flex;gap:12px;align-items:flex-end;height:120px"><i style="background:#2f6fed;width:48px;height:90px"></i><i style="background:#2f6fed;width:48px;height:112px"></i><i style="background:#2f6fed;width:48px;height:100px"></i></div></main></body>'
