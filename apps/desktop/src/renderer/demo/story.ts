import type { Dot } from '@shared/dot'
import type { Bot, Conclusion, ConversationLink, EntryData, Usage } from '@shared/models'
import type { WorkStatus, WorkTask } from '@shared/work'

// The website demo's story, on two computers. The MacBook Pro: four bots on a small `pace` project (an
// isoWeek / weeklyTotals bug), the "Ship room" group, replies quoting earlier messages and a pending
// approval (same story as web/public/screens). The Mac mini, reached over SSH: the bots that test and
// deploy it.

const CWD = '/Users/demo/code/pace'

export type SeedBot = Pick<Bot, 'id' | 'name' | 'description' | 'avatarColor' | 'avatarShape' | 'backend' | 'model'> &
  Partial<Pick<Bot, 'kind' | 'members' | 'conversation' | 'mode' | 'status' | 'activity' | 'unread' | 'projectSettings' | 'compaction' | 'compactionTokens' | 'idleCompaction' | 'idleCompactionVia' | 'idleCompactionAdvice' | 'cacheWarming' | 'fallbacks' | 'startedAt'>>

// What the host says of Compact while idle's time and size for a bot on a Claude plan.
const CLAUDE_IDLE: Bot['idleCompactionAdvice'] = {
  time: { text: '55 minutes', reason: "Claude Code reports that this chat's cache lasts 1 hour.", past: [{ minutes: 60, note: 'The cache is gone by then, so the summary costs more.' }] },
  size: {
    tokens: 100_000, reason: 'From this size on, a summary costs less than reading the chat again.',
    under: 'Below 100K, a summary costs more than it saves.',
  },
  minutes: { min: 5, max: 1440, presets: [30, 60, 120, 240, 480] },
}

const bots: SeedBot[] = [
  { id: 'pacer', name: 'Pacer', description: 'Owns the pace math', avatarColor: 'orange', avatarShape: 'squircle', backend: 'claude', model: 'opus', mode: 'default', status: 'needsYou', activity: 'Needs approval: Edit src/pace.js', unread: 1,
    // Summarize long chats: Auto, with Compact while idle on through Claude Code's own /compact.
    compaction: 'off', compactionTokens: { min: 50_000, max: 960_000, step: 10_000, presets: [1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => n * 100_000) },
    idleCompaction: true, idleCompactionVia: '/compact', idleCompactionAdvice: CLAUDE_IDLE },
  { id: 'scout', name: 'Scout', description: 'Finds things in the repo and builds them', avatarColor: 'green', avatarShape: 'cloud', backend: 'codex', model: null, unread: 1 },
  {
    id: 'reviewer', name: 'Reviewer', description: 'Reviews every change before it ships', avatarColor: 'violet', avatarShape: 'blob', backend: 'claude', model: 'sonnet', unread: 1,
    // Not asked yet about the project's agent settings: its chat has the offer (`projectSettingsOffer`).
    projectSettings: {
      project: CWD, state: 'ask',
      files: [
        { path: 'CLAUDE.md', name: 'CLAUDE.md', agent: 'claude', category: 'instructions', status: 'linked' },
        { path: '.claude/skills/release', name: 'release', agent: 'claude', category: 'skills', status: 'linked' },
        { path: '.mcp.json', name: '.mcp.json', agent: 'claude', category: 'mcp', status: 'linked', servers: [{ name: 'postgres', as: 'postgres' }, { name: 'memory', as: 'project-memory' }] },
      ],
    },
  },
  // Keep the cache warm alone, off, as a bot on an agent that sends its own pings (pi) has it.
  { id: 'relay', name: 'Relay', description: 'Writes the release notes', avatarColor: 'blue', avatarShape: 'tablet', backend: 'codex', model: null, unread: 1, cacheWarming: false },
  { id: 'ship', kind: 'group', members: ['pacer', 'scout', 'reviewer'], name: 'Ship room', description: 'Getting weeklyTotals out', avatarColor: 'gray', avatarShape: 'blob', backend: '', model: null },
  // Conversations, reached from their capsules: two bots, a bot and the thread it handed work to, and two threads.
  { id: 'scout-pacer', kind: 'group', members: ['scout', 'pacer'], conversation: { counterparts: { scout: 'Pacer', pacer: 'Scout' }, peer: null, level: 'allow', threads: [] }, name: 'Scout ⇄ Pacer', description: '', avatarColor: 'gray', avatarShape: 'blob', backend: '', model: null },
  { id: 'relay-notes', kind: 'group', members: ['relay', 'thread-notes'], conversation: { topic: 'Release 1.4', counterparts: { relay: 'Draft the 1.4 release notes', 'thread-notes': 'Relay' }, peer: null, level: 'allow', threads: [{ id: 'thread-notes', taskId: 'task-thread-notes', title: 'Draft the 1.4 release notes', botId: 'relay' }] }, name: 'Relay ⇄ Draft the 1.4 release notes', description: '', avatarColor: 'gray', avatarShape: 'blob', backend: '', model: null },
  { id: 'chart-sync', kind: 'group', members: ['thread-chart', 'thread-plan-sync'], conversation: { topic: 'Sync and chart units', counterparts: { 'thread-chart': 'Offline sync', 'thread-plan-sync': 'Add a weekly pace chart' }, peer: null, level: 'allow', threads: [{ id: 'thread-chart', taskId: 'task-thread-chart', title: 'Add a weekly pace chart', botId: 'scout' }, { id: 'thread-plan-sync', taskId: 'task-thread-plan-sync', title: 'Offline sync', botId: 'scout' }] }, name: 'Add a weekly pace chart ⇄ Offline sync', description: '', avatarColor: 'gray', avatarShape: 'blob', backend: '', model: null },
]

export const cwd = CWD

export interface SeedEntry {
  id: string
  botId: string
  kind: string
  /** Minutes ago. */
  at: number
  data: EntryData
}

/** `quoting`: the bot reply it answers, quoted like the host does. */
const user = (id: string, botId: string, at: number, text: string, quoting?: SeedEntry): SeedEntry => ({
  id, botId, kind: 'user', at,
  data: { text, status: 'sent', ...(quoting ? { replyTo: { id: quoting.id, author: quoting.data.author ?? botId, text: quoting.data.text ?? '' } } : {}) },
})
const reply = (id: string, botId: string, author: string, at: number, text: string, reports?: EntryData['reports']): SeedEntry => ({
  id, botId, kind: 'agent', at, data: {
    text, final: true, author, reports,
    fromThread: bots.find(bot => bot.id === botId)?.conversation?.threads.find(thread => thread.id === author),
  },
})
/** A message of a conversation as a chat that is a side of it shows it, and what the conversation settled on: `on`, the
 * message of its page with that conclusion's card. */
const linked = (id: string, botId: string, at: number, conversation: ConversationLink): SeedEntry => ({ id, botId, kind: 'notice', at, data: { style: 'info', text: '', conversation } })
const settled = (id: string, botId: string, at: number, on: string, conclusion: Conclusion): SeedEntry => ({ id, botId, kind: 'notice', at, data: { style: 'info', text: '', conclusion, conversationAnchor: on } })
const thought = (id: string, botId: string, at: number, text: string): SeedEntry => ({ id, botId, kind: 'thought', at, data: { text, author: botId } })
const tool = (id: string, botId: string, at: number, title: string, toolKind: string, output = ''): SeedEntry => ({ id, botId, kind: 'tool', at, data: { title, toolKind, status: 'completed', output, author: botId } })
const run = (id: string, botId: string, at: number, command: string, output: string): SeedEntry => ({ id, botId, kind: 'tool', at, data: { title: command, toolKind: 'execute', command, status: 'completed', output, author: botId } })

const weeklyPatch = [
  '@@ -18,3 +18,15 @@ export function isoWeek(date) {',
  ' ',
  '+export function weeklyTotals(runs) {',
  '+  const weeks = {}',
  '+  for (const run of runs) {',
  '+    const key = isoWeek(run.date)',
  '+    const week = (weeks[key] ??= { distance: 0, time: 0 })',
  '+    week.distance += run.distance',
  '+    week.time += run.time',
  '+  }',
  '+  return weeks',
  '+}',
].join('\n')

const isoWeekPatch = [
  '@@ -4,9 +4,10 @@ export function isoWeek(date) {',
  '   const d = new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()))',
  '-  const year = d.getUTCFullYear()',
  '   d.setUTCDate(d.getUTCDate() + 4 - (d.getUTCDay() || 7))',
  '+  // The ISO year is the year of the Thursday of this week.',
  '+  const year = d.getUTCFullYear()',
  '   const start = new Date(Date.UTC(year, 0, 1))',
  '   const week = Math.ceil(((d - start) / 86400000 + 1) / 7)',
  '   return `${year}-W${String(week).padStart(2, "0")}`',
].join('\n')

const relaySummary = reply('l2', 'relay', 'relay', 40, 'Added `weeklyTotals` to group run distance and time by ISO week, with a test for the 2026 to 2027 rollover. Reviewer found no blockers. An invalid-date guard is being added in Ship room.')
const scoutGuard = reply('g3', 'ship', 'scout', 19, 'Added the guard: `weeklyTotals` now throws a `RangeError` on an invalid date, and all 5 tests pass. Weeks are still grouped in UTC, so say if they should follow the runner\'s local time instead.')

/** The offer a new bot gets when its default project has agent settings of its own. */
const projectSettingsOffer: SeedEntry = {
  id: 'r0', botId: 'reviewer', kind: 'notice', at: 240,
  data: { style: 'info', projectSettings: CWD, text: "pace has its own agent settings: CLAUDE.md, .claude/skills/release, .mcp.json. Use them in this chat? Codync links them into the bot's folder, so edits in the project apply here too." },
}

const entries: SeedEntry[] = [
  projectSettingsOffer,
  // Scout builds weeklyTotals.
  user('s1', 'scout', 58, 'Add a weeklyTotals(runs) helper that sums distance and time per ISO week, with a test.'),
  thought('s2', 'scout', 58, 'isoWeek already lives in src/pace.js, so weeklyTotals can key on it and stay small.'),
  tool('s3', 'scout', 57, 'Read src/pace.js', 'read'),
  { id: 's4', botId: 'scout', kind: 'tool', at: 57, data: { title: 'Edit src/pace.js', toolKind: 'edit', status: 'completed', author: 'scout', diffs: [{ path: 'src/pace.js', added: 10, removed: 0, isNew: false, startLine: 18, patch: weeklyPatch }] } },
  run('s5', 'scout', 56, 'npm test', '✓ isoWeek: mid year\n✓ isoWeek: first week\n✓ weeklyTotals: sums one week\n✓ weeklyTotals: week that crosses into 2027\n\n4 passing (12ms)'),
  { id: 's5b', botId: 'scout', kind: 'tool', at: 56, data: { title: 'mcp__chat__send_message', toolKind: 'other', status: 'completed', author: 'scout', bookkeeping: false, tool: { server: 'chat', name: 'send_message', title: 'Ask Pacer for help', icon: 'bot' }, input: { to: 'bot:pacer', text: 'weeklyTotals is in src/pace.js: check its pace math against yours when you have a minute.' } } },
  linked('s5c', 'scout', 56, { id: 'scout-pacer', name: 'Pacer', status: 'completed' }),
  settled('s5d', 'scout', 55, 'c2', { conversation: 'scout-pacer', from: 'Pacer', to: 'Scout', topic: 'Pace math in weeklyTotals', text: 'The pace math matches, and the New Year fix covers weeklyTotals too.', level: 'allow' }),
  reply('c1', 'scout-pacer', 'scout', 56, 'weeklyTotals is in src/pace.js: check its pace math against yours when you have a minute.'),
  reply('c2', 'scout-pacer', 'pacer', 55, 'Checked: it matches mine. It reuses `isoWeek`, so my New Year fix covers it too.', [
    { home: 'scout', through: 2, to: 'Scout', from: 'Pacer', topic: 'Pace math in weeklyTotals', level: 'allow', delivery: 'home', text: 'The pace math **matches**, and the New Year fix covers `weeklyTotals` too.' },
    { home: 'pacer', through: 2, to: 'Pacer', from: 'Scout', topic: 'Pace math in weeklyTotals', level: 'allow', delivery: 'home', text: 'Keep the year boundary covered in the `weeklyTotals` tests.' },
  ]),
  reply('s6', 'scout', 'scout', 55, 'I added `weeklyTotals(runs)` to `src/pace.js`. It takes runs shaped like `{ date, distance, time }`, groups them by ISO week in UTC (keys like `"2026-W53"`) and sums distance and time. The new test covers the week that crosses into 2027. All 4 tests pass and nothing is committed yet.'),

  // Reviewer looks it over.
  user('r1', 'reviewer', 50, 'Review weeklyTotals before we ship it.'),
  tool('r2', 'reviewer', 49, 'Read src/pace.js', 'read'),
  tool('r3', 'reviewer', 49, 'Read test/pace.test.js', 'read'),
  reply('r4', 'reviewer', 'reviewer', 48, 'I found no blockers. The ISO week math is right, including the New Year edge.\n\nTwo small things:\n- A bad date becomes a `"NaN-WNaN"` bucket instead of an error.\n- Weeks are grouped in UTC, so a late evening run west of UTC can land in the next week.'),

  // Relay writes it up; a reply quotes its summary.
  user('l1', 'relay', 41, 'Summarize what changed in pace today for the team channel.'),
  relaySummary,
  user('l3', 'relay', 38, 'Make it one line for the changelog.', relaySummary),
  reply('l4', 'relay', 'relay', 38, 'Pace now shows your weekly distance and time totals.'),

  // Relay hands the release notes to a thread.
  user('l5', 'relay', 34, 'Draft the release notes for 1.4 too.'),
  linked('l6', 'relay', 34, { id: 'relay-notes', name: 'Draft the 1.4 release notes', status: 'completed', lead: 'handedOut' }),
  settled('l7', 'relay', 31, 'n2', { conversation: 'relay-notes', from: 'Draft the 1.4 release notes', to: 'Relay', topic: 'Release 1.4', text: 'The 1.4 draft is ready for review.', level: 'allow' }),
  reply('n1', 'relay-notes', 'relay', 34, 'Draft the 1.4 release notes in docs/release-1.4.md from what changed since 1.3.'),
  reply('n2', 'relay-notes', 'thread-notes', 31, 'The draft is in `docs/release-1.4.md`: weekly totals first, the New Year week fix second.', [
    { home: 'relay', to: 'Relay', from: 'Draft the 1.4 release notes', topic: 'Release 1.4', level: 'allow', through: 2, delivery: 'home', text: 'The 1.4 draft is ready for review.' },
  ]),
  reply('l8', 'relay', 'relay', 31, 'The 1.4 notes are drafted in `docs/release-1.4.md`: weekly totals first, then the New Year week fix.'),

  // Two of Scout's threads settle who changes what.
  reply('k1', 'chart-sync', 'thread-chart', 37, 'I renamed `weeklyTotals().time` to `seconds` for the chart. Does the sync read it?'),
  reply('k2', 'chart-sync', 'thread-plan-sync', 36, 'No, sync only sends raw runs. Go ahead.', [
    { home: 'thread-chart', to: 'Add a weekly pace chart', from: 'Offline sync', topic: 'Sync and chart units', level: 'allow', through: 2, delivery: 'home', text: 'Use `seconds` in the chart. No sync changes needed.' },
    { home: 'thread-plan-sync', to: 'Offline sync', from: 'Add a weekly pace chart', topic: 'Sync and chart units', level: 'allow', through: 2, delivery: 'home', text: 'Sync still sends raw runs.' },
  ]),

  // Ship room.
  user('g1', 'ship', 22, 'Is weeklyTotals ready to ship? One short sentence each.'),
  reply('g2', 'ship', 'reviewer', 21, 'Almost: the week math is right and all 4 tests pass, but a bad date gets bucketed as `"NaN-WNaN"` instead of raising an error. @Scout, can you add an invalid-date guard?'),
  scoutGuard,
  user('g4', 'ship', 17, 'UTC is right, keep it.', scoutGuard),
  reply('g5', 'ship', 'scout', 17, 'Got it, UTC stays. I left a comment above `weeklyTotals` so nobody flips it later.'),
  reply('g6', 'ship', 'pacer', 15, 'Ship it once my `isoWeek` New Year fix lands. Dec 30, 2024 still comes out as 2024-W01 instead of 2025-W01.'),

  // Pacer waits for approval.
  user('p1', 'pacer', 9, 'Fix the isoWeek New Year bug you mentioned.'),
  thought('p2', 'pacer', 9, 'The year is read before moving to the Thursday of the week, so late December dates get the wrong ISO year.'),
  tool('p3', 'pacer', 8, 'Read src/pace.js', 'read'),
  { id: 'p4', botId: 'pacer', kind: 'agent', at: 7, data: { text: 'Found it: the year comes from the date itself, not from the Thursday of its week.', final: false, author: 'pacer' } },
  {
    id: 'p5', botId: 'pacer', kind: 'permission', at: 6,
    data: {
      title: 'Edit src/pace.js', toolKind: 'edit', cwd: CWD, status: 'pending', selected: undefined, author: 'pacer',
      diffs: [{ path: 'src/pace.js', added: 2, removed: 1, isNew: false, startLine: 4, patch: isoWeekPatch }],
      options: [
        { optionId: 'allow', name: 'Yes', kind: 'allow_once' },
        { optionId: 'always', name: 'Yes, allow all edits during this session', kind: 'allow_always' },
        { optionId: 'deny', name: 'No', kind: 'reject_once' },
      ],
    },
  },
]

const replies: Record<string, string[]> = {
  pacer: [
    'Sure. I\'ll keep it inside `src/pace.js` and rerun `npm test` when it\'s done.',
    'Makes sense. The week math is the risky part, so I\'ll add a test for it first.',
    'Good call. Nothing else imports that function, so it\'s a one-file change.',
  ],
  scout: [
    'On it. I\'ll grep the repo first so we know what else touches it.',
    'Done a quick pass: only `src/pace.js` and its test use it, so the change stays small.',
    'Sure. I\'ll write the test first, then make it pass.',
  ],
  reviewer: [
    'I\'ll look at the diff once it lands and flag anything that isn\'t a nit.',
    'Looks fine to me. Just keep the test for the New Year week, that\'s where it broke before.',
    'One thing to watch: dates without a time zone are read as UTC. Worth a comment.',
  ],
  relay: [
    'Here\'s a draft: "Pace now groups your runs by week, with totals for distance and time."',
    'Noted. I\'ll fold that into the release notes for the next version.',
    'Short version for the channel: weekly totals are in, a New Year week fix is next.',
  ],
}

/** A thread of a bot's, with its transcript: one the user started notifies (its `dot`), one a routine ran doesn't. */
export interface SeedThread {
  id: string
  botId: string
  title: string
  status: WorkStatus
  /** Minutes ago it started, and how long it ran. */
  at: number
  ran: number
  origin: 'user' | 'bot'
  dot?: Dot
  /** The routine whose run it is. */
  routine?: string
  result?: string
  said: ({ kind: 'user' | 'agent'; text: string } | { kind: 'notice' } & Pick<EntryData, 'conversation' | 'conclusion' | 'conversationAnchor'>)[]
  /** What else its row says: where it works, its pull request, what it waits for. */
  row?: Partial<WorkTask>
  /** A plan thread's saved plan: it lists in its group under a Plans label (marked on its row elsewhere) and its plan opens beside it. */
  plan?: { title: string; text: string }
}

const threads: SeedThread[] = [
  {
    id: 'thread-chart', botId: 'scout', title: 'Add a weekly pace chart', status: 'done', at: 40, ran: 6, origin: 'user', dot: 'unread',
    said: [
      { kind: 'user', text: 'Add a small chart of the weekly pace under the totals.' },
      { kind: 'notice', conversation: { id: 'chart-sync', name: 'Offline sync', status: 'completed' } },
      { kind: 'notice', conversationAnchor: 'k2', conclusion: { conversation: 'chart-sync', from: 'Offline sync', to: 'Add a weekly pace chart', topic: 'Sync and chart units', text: 'Use seconds in the chart. No sync changes needed.', level: 'allow' } },
      { kind: 'agent', text: 'Done: `WeeklyChart` draws the last 12 weeks from `weeklyTotals`, under the totals card. Tests pass.' },
    ],
  },
  {
    id: 'thread-nightly', botId: 'scout', title: 'Nightly test run', status: 'failed', at: 300, ran: 7, origin: 'bot', routine: 'nightly', result: '1 test failed: sync › uploads a run recorded offline',
    said: [{ kind: 'agent', text: '212 of 213 tests pass. `sync › uploads a run recorded offline` timed out.' }],
  },
  {
    id: 'thread-plan-sync', botId: 'scout', title: 'Offline sync', status: 'done', at: 18, ran: 4, origin: 'user',
    said: [
      { kind: 'user', text: 'Plan how runs recorded offline should sync once the phone is back online.' },
      { kind: 'agent', text: 'I read `sync/queue.js` and the upload tests and saved a first plan beside this thread. One question: should a run edited on two devices keep the newer edit, or ask?' },
    ],
    plan: {
      title: 'Offline sync',
      text: '# Offline sync\n\n## Goal\nRuns recorded offline upload once the phone is back online, in order, without duplicates.\n\n## Steps\n1. Keep unsent runs in `sync/queue.js` with a stable id.\n2. Retry with backoff when the network returns.\n3. Skip a run the server already has (match on id).\n\n## Tests\n- `sync › uploads a run recorded offline` passes reliably.\n- A run queued twice uploads once.\n\n## Out of scope\nConflicts between devices (waiting on your answer).',
    },
  },
  {
    id: 'thread-notes', botId: 'relay', title: 'Draft the 1.4 release notes', status: 'done', at: 34, ran: 3, origin: 'bot',
    said: [
      { kind: 'user', text: 'Draft the 1.4 release notes in docs/release-1.4.md from what changed since 1.3.' },
      { kind: 'agent', text: 'The draft is in `docs/release-1.4.md`: weekly totals first, the New Year week fix second.' },
    ],
  },
  {
    id: 'thread-readme', botId: 'relay', title: 'Update the README for weekly totals', status: 'done', at: 120, ran: 3, origin: 'user',
    said: [
      { kind: 'user', text: 'Mention weekly totals in the README.' },
      { kind: 'agent', text: 'Added a "Weekly totals" section with a screenshot placeholder.' },
    ],
  },
]

/** One computer in the demo: what its host says about itself, its bots and their history. */
export interface DemoComputer {
  id: string
  name: string
  /** The host's `Device` (laptop, macmini…): the computer's icon. */
  device: string
  bots: SeedBot[]
  entries: SeedEntry[]
  /** Its bots' threads. */
  threads?: SeedThread[]
  /** What a bot says back to a new message: rotated so repeated sends read differently. */
  replies: Record<string, string[]>
}

export const macBook: DemoComputer = { id: 'demo-mac', name: 'MacBook Pro', device: 'laptop', bots, entries, threads, replies }

const e2eRun = '212 passing (6m 04s)\n1 failing\n\n1) sync › uploads a run recorded offline:\n   Error: Timeout of 30000ms exceeded'

export const macMini: DemoComputer = {
  id: 'demo-mini',
  name: 'Mac mini',
  device: 'macmini',
  bots: [
    { id: 'tester', name: 'Tester', description: 'Runs the full e2e suite', avatarColor: 'cyan', avatarShape: 'hex', backend: 'claude', model: 'sonnet', unread: 1 },
    // Asked from the MacBook Pro, which this computer lets in at Auto.
    { id: 'tester-scout', kind: 'group', members: ['tester'], conversation: { peer: { id: 'scout@macbook-pro', name: 'Scout on macbook-pro', label: 'Scout', place: 'macbook-pro' }, level: 'auto', threads: [] }, name: 'Tester ⇄ Scout on macbook-pro', description: '', avatarColor: 'gray', avatarShape: 'blob', backend: '', model: null },
    { id: 'harbor', name: 'Harbor', description: 'Deploys pace to staging', avatarColor: 'magenta', avatarShape: 'pebble', backend: 'codex', model: null, unread: 1 },
  ],
  entries: [
    user('t1', 'tester', 95, 'Run the full e2e suite on main and tell me what fails.'),
    run('t2', 'tester', 94, 'npm run e2e', e2eRun),
    run('t3', 'tester', 87, 'npm run e2e -- --grep "recorded offline"', '1 passing (21s)'),
    reply('t4', 'tester', 'tester', 86, '212 of 213 pass. `sync › uploads a run recorded offline` timed out after 30 s, then passed when I ran it alone, so it looks flaky rather than broken. Nothing else failed.'),
    linked('t5', 'tester', 52, { id: 'tester-scout', name: 'Scout on macbook-pro', status: 'completed', incoming: true }),
    settled('t6', 'tester', 50, 'x2', { conversation: 'tester-scout', from: 'Scout on macbook-pro', to: 'Tester', topic: 'weeklyTotals in the e2e suite', text: 'The e2e suite passes with weeklyTotals in.', level: 'auto' }),
    reply('x1', 'tester-scout', 'scout@macbook-pro', 52, 'Can you run the e2e suite with my weeklyTotals change?'),
    reply('x2', 'tester-scout', 'tester', 50, 'All 213 pass with it in.', [
      { home: 'tester', to: 'Tester', from: 'Scout on macbook-pro', topic: 'weeklyTotals in the e2e suite', level: 'auto', through: 2, delivery: 'home', text: 'The e2e suite passes with `weeklyTotals` in.' },
    ]),
    user('h1', 'harbor', 30, 'Deploy to staging once the isoWeek fix is on main.'),
    reply('h2', 'harbor', 'harbor', 29, 'Will do. I\'m watching main: when the fix lands I\'ll build, deploy to staging and check `/health` before I tell you.'),
  ],
  replies: {
    tester: [
      'Running it now. The full suite takes about 6 minutes on this Mac mini.',
      'Sure. I\'ll run the sync tests first, they\'re the slow ones.',
      'On it. I\'ll post what fails here when it\'s done.',
    ],
    harbor: [
      'Got it. Staging first, production only after you say so.',
      'Sure. I\'ll post the build number and the staging link here once it\'s up.',
      'I\'ll watch `/health` and the error rate for 10 minutes after the deploy.',
    ],
  },
}

export const waitingReply = 'I\'m still waiting on your approval for the `isoWeek` edit. Once you allow it, I\'ll keep going.'
export const approvedReply = 'Fixed: `isoWeek` now takes the year from the Thursday of the week, so Dec 30, 2024 is 2025-W01. I added a test for it and all 6 tests pass.'
export const deniedReply = 'OK, I left `src/pace.js` alone. Want me to explain the fix so you can make it yourself?'

export function usage(now: number): Usage {
  const hours = (h: number) => now + h * 3_600_000
  return {
    providers: [
      { id: 'claude', name: 'Claude', source: 'statusline', updatedAt: now, windows: [
        { id: 'five_hour', label: '5-hour', percent: 38, resetsAt: hours(2.4) },
        { id: 'seven_day', label: 'Weekly', percent: 61, resetsAt: hours(70) },
      ] },
      { id: 'codex', name: 'Codex', source: 'sessions', updatedAt: now, windows: [
        { id: 'primary', label: '5-hour', percent: 22, resetsAt: hours(3.1) },
        { id: 'secondary', label: 'Weekly', percent: 47, resetsAt: hours(95) },
      ] },
    ],
    services: [
      { id: 'claude', name: 'Claude', shown: true },
      { id: 'codex', name: 'Codex', shown: true },
    ],
  }
}

/** Where each agent comes from on the demo Mac (`agentInstall`): Claude Code through its ACP build, Codex's own CLI. */
export function agentInstall(backend: string) {
  switch (backend) {
    case 'claude':
      return { cli: { path: '/opt/homebrew/bin/claude', version: '2.1.4', addedBy: 'computer' }, build: { id: 'claude-acp', version: '0.18.0', launch: 'download', downloaded: true }, runs: 'build' }
    case 'codex':
      return { cli: { path: '/opt/homebrew/bin/codex', version: '0.98.0', addedBy: 'computer' }, build: null, runs: 'cli' }
    default:
      return { cli: null, build: null, runs: null }
  }
}

/** The demo Mac's MCP servers per agent (`agentMcp`): made-up names, one login only. */
export function agentMcp(backend: string, now: number) {
  const account = (name: string, detail: string, state: string) => ({ name, group: 'account', state, detail })
  const shared = (name: string, detail: string, state: string, reason?: string) => ({ name, group: 'shared', state, detail, ...(reason ? { reason } : {}) })
  switch (backend) {
    case 'claude':
      return {
        supported: true,
        checkedAt: now - 120_000,
        servers: [
          account('claude.ai Gmail', 'mail.example.com', 'connected'),
          account('claude.ai Google Calendar', 'calendar.example.com', 'connected'),
          account('claude.ai Slack', 'chat.example.com', 'needsAuth'),
          account('claude.ai Notion', 'notes.example.com', 'needsAuth'),
          account('claude.ai Linear', 'issues.example.com', 'connected'),
          shared('postgres', 'psql', 'connected'),
          shared('plugin:deploy:deploy', 'deploy.example.com', 'failed', 'Demo data: this server was not reachable.'),
        ],
      }
    case 'codex':
      return {
        supported: true,
        checkedAt: now - 60_000,
        servers: [
          account('GitHub', 'chatgpt.com', 'connected'),
          account('Gmail', 'chatgpt.com', 'connected'),
          account('Google Drive', 'chatgpt.com', 'disabled'),
          shared('memory', 'npx', 'connected'),
        ],
      }
    default:
      return { supported: false, checkedAt: now, servers: [] }
  }
}

/** Codync Screen set up, every permission granted: Settings → Computer access shows it ready. */
export const screenStatus = {
  permissionApp: 'Codync Screen', enabled: true, connected: true, platform: 'macos', capture: true, input: true, userControl: true, agentBot: null, computerUse: true, viewers: 0,
  capabilities: [{ feature: 'computerUse', level: 'full', backend: 'driver' }, { feature: 'remoteScreen', level: 'full' }],
  displays: [{ id: 1, name: 'Built-in Retina Display', width: 3024, height: 1964, main: true }],
}

/** The paired devices (`devices`): the user's iPhone, paired with the QR code, on the MacBook Pro only. */
export function devices(computer: DemoComputer, now: number) {
  return computer === macBook ? [{ key: 'demo-iphone', name: 'iPhone', platform: 'ios', source: 'local', createdAt: now - 20 * 86_400_000, lastSeenAt: now - 5 * 60_000, connected: true }] : []
}
