import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bot } from '../../shared/models.ts'
import type { WorkStatus, WorkTask } from '../../shared/work.ts'
import { threadMenuItems, type ThreadMenuActions } from './thread-menu.ts'

const task = (id: string, status: WorkStatus, change: Partial<WorkTask> = {}): WorkTask => ({
  id, title: `Title ${id}`, status, activity: '', thread: null, wait: null, cutIn: false, createdAt: 1000, startedAt: null, endedAt: null, result: '', source: null, worktree: null, folder: null, ownFolder: false, talk: false, agent: null, talkFiles: false, seat: null, runsOn: null, background: [], pr: null, origin: 'bot', dot: null, ...change,
})
const bot = (work: WorkTask[], change: Partial<Bot> = {}) => ({ id: 'b', work, maxThreads: 1, plain: false, ...change }) as Bot

/** The menu's titles, a `—` where a divider starts a part; and what each action did. */
function menu(b: Bot, t: WorkTask, canStart = true) {
  const did: string[] = []
  const log = (name: string) => () => did.push(name)
  const act: ThreadMenuActions = {
    open: log('open'), openChat: log('chat'), startAnother: log('new'), stop: log('stop'), cutIn: log('cutIn'),
    switchBack: log('switchBack'), startAnyway: log('startAnyway'), openSettings: log('settings'),
    first: log('first'), retry: log('retry'), drop: log('drop'), copy: (text) => did.push(`copy ${text}`),
    openLink: (url) => did.push(`link ${url}`),
  }
  const items = threadMenuItems(b, t, canStart, true, '/Users/me', act)
  return { titles: items.flatMap((i) => (i.divider ? ['—', i.title] : [i.title])), items, did, act }
}

test('a working thread opens, goes to its chat, starts another, stops and copies, and is never dropped while it runs', () => {
  const working = task('w', 'working', { thread: 'th', folder: '/repo' })
  const { titles, items, did } = menu(bot([working]), working)
  assert.deepEqual(titles, ['Open thread', 'Open chat', 'New thread', '—', 'Stop', '—', 'Copy title', '/repo'])
  for (const item of items) item.action?.()
  assert.deepEqual(did, ['open', 'chat', 'new', 'stop', 'copy Title w', 'copy /repo'])
})

test('one that needs the user is answered in the chat', () => {
  const asking = task('a', 'needsYou', { thread: 'th' })
  assert.deepEqual(menu(bot([asking]), asking).titles.slice(0, 2), ['Open thread', 'Answer in chat'])
})

test('one that needs the user only until a usage limit resets has no card in the chat: it just opens the chat', () => {
  const resting = task('r', 'needsYou', { thread: 'th', wait: { kind: 'limitReset', ahead: 0 } })
  assert.deepEqual(menu(bot([resting]), resting).titles.slice(0, 2), ['Open thread', 'Open chat'])
})

test('a waiting one goes first, or cuts in when it is first and every place is taken, and can be dropped', () => {
  const working = task('w', 'working')
  const first = task('q1', 'waiting')
  const second = task('q2', 'waiting')
  const b = bot([working, first, second])
  assert.deepEqual(menu(b, second).titles, ['Open chat', 'New thread', '—', 'First', '—', 'Copy title', '—', 'Drop'])
  assert.deepEqual(menu(b, first).titles, ['Open chat', 'New thread', '—', 'Cut in', '—', 'Copy title', '—', 'Drop'])
  assert.equal(menu(b, second).items.at(-1)?.destructive, true)
})

test('one the usage guard holds starts anyway or opens its setting first, and can be dropped', () => {
  const working = task('w', 'working')
  const held = task('q', 'waiting', { wait: { kind: 'usage', ahead: 0, agent: 'Claude Code' } })
  const { titles, items, did } = menu(bot([working, held], { slowNearLimit: true }), held)
  assert.deepEqual(titles, ['Open chat', 'New thread', '—', 'Start anyway', 'Slow down near usage limit', '—', 'Copy title', '—', 'Drop'])
  for (const item of items.slice(2, 4)) item.action?.()
  assert.deepEqual(did, ['startAnyway', 'settings'])
  const old = menu(bot([working, held], { slowNearLimit: null }), held).titles
  assert.ok(!old.includes('Start anyway') && !old.includes('Slow down near usage limit'), 'a host without the setting')
})

test('an ended one is tried again unless another bot asked for it, and the box without a bot has no chat', () => {
  const failed = task('f', 'failed', { thread: 'th' })
  assert.deepEqual(menu(bot([failed]), failed, false).titles, ['Open thread', 'Open chat', '—', 'Try again', '—', 'Copy title', '—', 'Drop'])
  const asked = task('r', 'failed', { source: { kind: 'request', id: 'other' } })
  assert.ok(!menu(bot([asked]), asked).titles.includes('Try again'))
  const plain = task('p', 'done', { thread: 'th' })
  assert.ok(!menu(bot([plain], { plain: true }), plain).titles.includes('Open chat'))
})

test('a thread tied to a pull request opens it in the browser, after the thread', () => {
  const pr = { number: 7, url: 'https://github.com/o/r/pull/7', state: 'open' as const, checks: null, review: null }
  const done = task('d', 'done', { thread: 'th', pr })
  const { titles, items, did } = menu(bot([done]), done)
  assert.deepEqual(titles.slice(0, 3), ['Open thread', 'Open pull request', 'Open chat'])
  items[1]?.action?.()
  assert.deepEqual(did, ['link https://github.com/o/r/pull/7'])
})

test("the user's threads are renamed after Open thread where the computer can, a routine's run where its runs take messages", () => {
  const done = task('d', 'done', { thread: 'th' })
  const renamed: string[] = []
  const withRename = (t: WorkTask, routineRunsTalk = true) =>
    threadMenuItems(bot([t]), t, false, routineRunsTalk, '', { ...menu(bot([t]), t).act, rename: () => renamed.push(t.id) })
  const items = withRename(done)
  assert.deepEqual(items.slice(0, 2).map((i) => i.title), ['Open thread', 'Rename'])
  items[1]!.action?.()
  assert.deepEqual(renamed, ['d'])
  assert.ok(!menu(bot([done]), done).titles.includes('Rename'), 'an older host: none')
  assert.ok(withRename(done, false).map((i) => i.title).includes('Rename'), "a host before routine runs took messages: the user's own still")
  const run = task('r', 'done', { thread: 'th', source: { kind: 'routine', id: 'nightly' } })
  assert.ok(withRename(run).map((i) => i.title).includes('Rename'))
  assert.ok(!withRename(run, false).map((i) => i.title).includes('Rename'), 'a host from before 2.63.0 refuses it as read_only')
})

test('a thread on a fallback switches back to the head of its chain', () => {
  const fallback = { step: 1, agent: 'codex', loginProfile: null, model: null, head: { agent: 'claude', loginProfile: null }, headRest: null, headBack: false }
  const onStep = task('f', 'working', { thread: 'th', fallback })
  const { titles, items, did } = menu(bot([onStep]), onStep)
  assert.deepEqual(titles, ['Open thread', 'Open chat', 'New thread', '—', 'Switch back', 'Stop', '—', 'Copy title'])
  items.find((i) => i.title === 'Switch back')?.action?.()
  assert.deepEqual(did, ['switchBack'])
  assert.ok(!menu(bot([task('o', 'working')]), task('o', 'working')).titles.includes('Switch back'), 'only on a fallback')
})

test("where it works is the copy item: its worktree's branch, else its folder with home as ~, over Copy path", () => {
  const where = (change: Partial<WorkTask>) => menu(bot([]), task('w', 'done', { thread: 'th', ...change })).items.at(-2)!
  const tree = where({ folder: '/w/a/i', worktree: { branch: 'codync/fix-login', path: '/w/a/i' } })
  assert.deepEqual([tree.title, tree.icon, tree.detail, tree.verbatim], ['codync/fix-login', 'arrow.triangle.branch', 'Copy path', true])
  const folder = where({ folder: '/Users/me/code/app' })
  assert.deepEqual([folder.title, folder.icon], ['~/code/app', 'folder'])
  const own = where({ folder: '/Users/me/.codync/threads/1', ownFolder: true })
  assert.deepEqual([own.title, own.verbatim], ['Own folder', false])
  const copied = menu(bot([]), task('w', 'done', { thread: 'th', folder: '/Users/me/.codync/threads/1', ownFolder: true }))
  copied.items.at(-2)!.action!()
  assert.deepEqual(copied.did, ['copy /Users/me/.codync/threads/1'], 'Own folder still copies the real path')
})
