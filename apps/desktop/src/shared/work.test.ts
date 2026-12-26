import assert from 'node:assert/strict'
import { test } from 'node:test'
import { draftOf, normalizeBot, type Entry } from './models.ts'
import { contextLine, contextPercent, normalizeGroupChats, planLine, groupChatLine, wireMaxThreads, withLastChoice } from './work.ts'
import { agentOf, backgroundLabel, threadSections, NO_BOT_GROUP, botStatusGroup, canCutIn, canRename, canRetry, waitsForUsage, capsuleLabel, gitState, givesWay, taskLine, normalizeWork, outsideStatus, worksOutside, cardAsk, readOnlyReason, rosterLine, showsThreads, summaryLine, threadEntries, threadFallback, waitText, whereLine, wherePath, workCounts, workSections, workStatusWord, workingSince, type ThreadGrouping, type WorkTask, type WorkStatus, startedByLine, groupLine } from './work.ts'

const same = (text: string) => text
const task = (id: string, status: WorkStatus = 'working', change: Partial<WorkTask> = {}): WorkTask => ({
  id, title: `Title ${id}`, status, activity: '', thread: null, wait: null, cutIn: false, createdAt: 1000, startedAt: null, endedAt: null, result: '', source: null, worktree: null, folder: null, ownFolder: false, remote: null, talk: false, agent: null, talkFiles: false, seat: null, runsOn: null, background: [], pr: null, origin: 'bot', dot: null, ...change,
})
const ids = (tasks: WorkTask[]) => tasks.map((t) => t.id)

test('a bot from a host before the box has no work and no ceiling, and one with a box keeps the tasks it can read', () => {
  const old = normalizeBot({ id: 'b' })
  assert.deepEqual(old.work, [])
  assert.equal(old.maxThreads, null)
  assert.equal('maxThreads' in JSON.parse(JSON.stringify(draftOf(old))), false, 'a save leaves the ceiling out for a host without one')
  const raw = [
    { id: 'i1', title: 'Audit', status: 'needsYou', activity: 'Reading', thread: 'thread-1', wait: null, cutIn: true, createdAt: 3, startedAt: 5, endedAt: null, result: '', source: null, worktree: null, runsOn: 'codex' },
    { id: 'i2', status: 'waiting', wait: { kind: 'behind', ahead: 2 } },
    { id: 'i3', status: 'waiting', wait: { kind: 'someday' } },
    { id: 'i4', status: 'waiting', wait: { kind: 'behind' } },
    { id: 'i7', status: 'waiting', wait: { kind: 'usage', ahead: 0, agent: 'Claude Code' } },
    { id: 'i5', status: 'paused' },
    { id: 'i6' },
    { title: 'no id', status: 'working' },
    null,
  ]
  const work = normalizeBot({ id: 'b', work: raw as WorkTask[] }).work
  assert.deepEqual(work, [
    { id: 'i1', title: 'Audit', status: 'needsYou', activity: 'Reading', thread: 'thread-1', wait: null, cutIn: true, createdAt: 3, startedAt: 5, endedAt: null, result: '', source: null, worktree: null, folder: null, ownFolder: false, remote: null, talk: false, agent: null, talkFiles: false, seat: null, runsOn: 'codex', background: [], pr: null, origin: 'bot', dot: null },
    { id: 'i2', title: '', status: 'waiting', activity: '', thread: null, wait: { kind: 'behind', ahead: 2 }, cutIn: false, createdAt: 0, startedAt: null, endedAt: null, result: '', source: null, worktree: null, folder: null, ownFolder: false, remote: null, talk: false, agent: null, talkFiles: false, seat: null, runsOn: null, background: [], pr: null, origin: 'bot', dot: null },
    { id: 'i3', title: '', status: 'waiting', activity: '', thread: null, wait: null, cutIn: false, createdAt: 0, startedAt: null, endedAt: null, result: '', source: null, worktree: null, folder: null, ownFolder: false, remote: null, talk: false, agent: null, talkFiles: false, seat: null, runsOn: null, background: [], pr: null, origin: 'bot', dot: null },
    { id: 'i4', title: '', status: 'waiting', activity: '', thread: null, wait: { kind: 'behind', ahead: 1 }, cutIn: false, createdAt: 0, startedAt: null, endedAt: null, result: '', source: null, worktree: null, folder: null, ownFolder: false, remote: null, talk: false, agent: null, talkFiles: false, seat: null, runsOn: null, background: [], pr: null, origin: 'bot', dot: null },
    { id: 'i7', title: '', status: 'waiting', activity: '', thread: null, wait: { kind: 'usage', ahead: 0, agent: 'Claude Code' }, cutIn: false, createdAt: 0, startedAt: null, endedAt: null, result: '', source: null, worktree: null, folder: null, ownFolder: false, remote: null, talk: false, agent: null, talkFiles: false, seat: null, runsOn: null, background: [], pr: null, origin: 'bot', dot: null },
  ], 'a status this app does not know, or none, leaves the task out; a reason it does not know reads as none')
})

test("a thread's working clock is the host's, and none from an older host", () => {
  const [now, old] = normalizeWork([{ id: 'a', status: 'working', startedAt: 5, activeSince: 8 }, { id: 'b', status: 'working', startedAt: 5 }])
  assert.equal(now!.activeSince, 8)
  assert.equal('activeSince' in old!, false)
  assert.equal(workingSince(now!), 8)
  assert.equal(workingSince(old!), 5, 'an older host says only when the task started')
  assert.equal(workingSince({ startedAt: 5, phase: 'awaiting' }), undefined, 'no clock while it waits to resend')
})

test("a thread's background work reads as the host sends it, and its capsule says what runs", () => {
  const [read] = normalizeWork([{ id: 't', status: 'working', background: [
    { id: 'w1', kind: 'workflow', name: 'code-change', activity: 'Review: diff', startedAt: 7 },
    { id: 'b1', kind: 'future', name: 'npm test', startedAt: 9 },
    { name: 'no id' },
  ] }])
  assert.deepEqual(read!.background, [
    { id: 'w1', name: 'code-change', activity: 'Review: diff', startedAt: 7 },
    { id: 'b1', name: 'npm test', activity: null, startedAt: 9 },
  ], 'what it can do nothing with is left out')
  assert.deepEqual(normalizeWork([{ id: 'o', status: 'working' }])[0]!.background, [], 'an older host says nothing')
  assert.equal(backgroundLabel(task('a'), (words) => words), null)
  const one = task('a', 'working', { background: [read!.background[0]!] })
  assert.deepEqual(backgroundLabel(one, (words) => words), { text: 'code-change · Review: diff', since: 7 })
  assert.deepEqual(backgroundLabel(task('a', 'working', { background: read!.background }), (words) => words), { text: 'code-change, npm test', since: 7 })
  assert.equal(backgroundLabel(one, (words) => `<${words}>`)?.text, '<code-change> · Review: diff', "work without a name has the computer's words for one")
})

test('the most threads at once is a whole number from 1 to 99', () => {
  assert.equal(normalizeBot({ id: 'b', maxThreads: 3 }).maxThreads, 3)
  assert.equal(normalizeBot({ id: 'b', maxThreads: 0 }).maxThreads, 1)
  assert.equal(normalizeBot({ id: 'b', maxThreads: 120 }).maxThreads, 99)
  assert.equal(normalizeBot({ id: 'b', maxThreads: '3' as unknown as number }).maxThreads, null)
  assert.equal(draftOf(normalizeBot({ id: 'b', maxThreads: 4 })).maxThreads, 4, 'the settings form edits it')
})

test('a bot with no ceiling reads null as unlimited, never as a host without the box, and saves it as null', () => {
  const unlimited = normalizeBot({ id: 'b', maxThreads: null })
  assert.equal(unlimited.maxThreads, 'unlimited')
  assert.equal(JSON.parse(JSON.stringify(draftOf(unlimited))).maxThreads, null, 'sent back as null, not dropped')
  const busy = [task('a'), task('b'), task('c'), task('d'), task('q', 'waiting')]
  assert.deepEqual([workSections(busy, 'unlimited').atOnce, workSections(busy, 'unlimited').free], [null, 0], '4 / ∞, no Free rows')
  assert.equal(canCutIn(busy, 'unlimited'), false, 'never full')
  // The cache keeps bots in the host's shape: each reads back as it was saved.
  for (const raw of [{ id: 'b', maxThreads: null }, { id: 'b', maxThreads: 4 }, { id: 'b' }]) {
    const bot = normalizeBot(raw)
    const cached = JSON.parse(JSON.stringify({ ...bot, maxThreads: wireMaxThreads(bot.maxThreads) }))
    assert.equal(normalizeBot(cached).maxThreads, bot.maxThreads, 'a cache round trip')
  }
})

test('the capsule shows only while a task is live or waiting', () => {
  assert.equal(capsuleLabel([], same), null)
  assert.equal(capsuleLabel([task('a', 'done'), task('b', 'failed'), task('c', 'stopped')], same), null)
})

test('one working task and nothing waiting reads as what it does, with its time and Stop', () => {
  const one = task('a', 'working', { activity: 'Running the tests', startedAt: 2000 })
  assert.deepEqual(capsuleLabel([one, task('z', 'done')], same), { mark: 'working', text: 'Running the tests', since: 2000, stops: one })
  assert.equal(capsuleLabel([task('a')], same)!.text, 'Title a', 'its title until it says what it does')
  const hant = (text: string) => (text === 'Thinking…' ? '思考中…' : `[${text}]`)
  assert.equal(capsuleLabel([task('a', 'working', { activity: 'Thinking…' })], hant)!.text, '思考中…', "a step the host names reads in the app's language")
  assert.equal(capsuleLabel([task('a')], hant)!.text, 'Title a', 'its title stays as the bot wrote it')
  const background = task('a', 'working', { activity: 'Thinking…', phase: 'background' })
  assert.equal(capsuleLabel([background], same)!.text, 'In the background', 'between turns, what its thread does')
})

test('several tasks read as how many work and wait', () => {
  const label = (statuses: WorkStatus[]) => capsuleLabel(statuses.map((s, n) => task(String(n), s)), same)!
  assert.deepEqual(label(['working', 'working', 'waiting', 'waiting', 'waiting']), { mark: 'working', text: '2 working · 3 waiting', since: null, stops: null })
  assert.equal(label(['working', 'working']).text, '2 working')
  const oneOfMany = label(['working', 'waiting'])
  assert.equal(oneOfMany.text, '1 working · 1 waiting', 'one working with others waiting counts them')
  assert.equal(oneOfMany.since, null)
  assert.equal(oneOfMany.stops?.id, '0', 'the one working task is the one Stop stops')
  assert.deepEqual(label(['waiting', 'waiting']), { mark: 'waiting', text: '2 waiting', since: null, stops: null })
  assert.equal(label(['waiting', 'done']).text, '1 waiting', 'ended tasks are not counted')
})

test('a task that needs the user leads the capsule, with the counts after it', () => {
  const label = (statuses: WorkStatus[]) => capsuleLabel(statuses.map((s, n) => task(String(n), s)), same)!
  assert.deepEqual(label(['needsYou', 'working', 'working', 'waiting']), { mark: 'needsYou', text: 'Needs you · 2 working · 1 waiting', since: null, stops: null })
  assert.equal(label(['needsYou', 'waiting']).text, 'Needs you · 1 waiting')
  const only = label(['needsYou'])
  assert.equal(only.text, 'Needs you')
  assert.equal(only.stops?.id, '0')
  assert.equal(label(['needsYou', 'needsYou']).text, 'Needs you')
  const hant = (text: string) => ({ 'Needs you': '需要你', '{count} working': '{count} 進行中', '{count} waiting': '{count} 等待中' })[text] ?? text
  assert.equal(capsuleLabel([task('a', 'needsYou'), task('b'), task('c', 'waiting')], hant)!.text, '需要你 · 1 進行中 · 1 等待中', 'the catalog places the count')
})

test('the counts leave out a part at none', () => {
  assert.equal(workCounts([], same), '')
  assert.equal(workCounts([task('a', 'needsYou'), task('b', 'done')], same), '')
  assert.equal(workCounts([task('a'), task('b', 'waiting'), task('c', 'waiting')], same), '1 working · 2 waiting')
})

test('a roster row says the most pressing thing first', () => {
  const work = [task('a', 'working'), task('b', 'working'), task('c', 'waiting')]
  const bot = (status: string, tasks: WorkTask[] = work, activity = '') => ({ status, activity, work: tasks })
  // Needs you: the chat's own card, then a task's.
  assert.deepEqual(rosterLine(bot('needsYou', work, 'Wants to run npm test'), same), { kind: 'needsYou', text: 'Wants to run npm test' })
  assert.deepEqual(rosterLine(bot('needsYou'), same), { kind: 'needsYou', text: 'Needs approval' })
  assert.deepEqual(rosterLine(bot('working', [...work, task('d', 'needsYou')], 'Thinking…'), same), { kind: 'needsYou', text: 'Needs you' })
  // Then what the chat itself does.
  assert.deepEqual(rosterLine(bot('working', work, 'Thinking…'), same), { kind: 'working', text: 'Thinking…' })
  assert.deepEqual(rosterLine(bot('working'), same), { kind: 'working', text: 'Working…' })
  // Then how many work, then how many wait.
  assert.deepEqual(rosterLine(bot('idle'), same), { kind: 'work', text: '2 working · 1 waiting' })
  assert.deepEqual(rosterLine(bot('idle', [task('c', 'waiting')]), same), { kind: 'work', text: '1 waiting' })
  assert.deepEqual(rosterLine(bot('error'), same), { kind: 'work', text: '2 working · 1 waiting' })
  // Else the row reads as usual: its last message.
  assert.equal(rosterLine(bot('idle', []), same), null)
  assert.equal(rosterLine(bot('idle', [task('a', 'done'), task('b', 'stopped')]), same), null)
})

test("the tray menu and the notch island say a bot's line in the roster row's order", () => {
  const work = [task('a', 'working'), task('b', 'working'), task('c', 'waiting')]
  const bot = (status: string, tasks: WorkTask[], activity = '', lastMessage: string | null = 'All done.') => ({ status, activity, work: tasks, lastMessage })
  assert.equal(summaryLine(bot('needsYou', work, 'Wants to run npm test'), same), 'Needs your response')
  assert.equal(summaryLine(bot('working', [...work, task('d', 'needsYou')], 'Thinking…'), same), 'Needs you', "a task's card comes before what the chat does")
  assert.equal(summaryLine(bot('working', work, 'Thinking…'), same), 'Thinking…')
  assert.equal(summaryLine(bot('idle', work), same), '2 working · 1 waiting', 'its work comes before the last message')
  assert.equal(summaryLine(bot('idle', [task('c', 'waiting')]), same), '1 waiting')
  assert.equal(summaryLine(bot('idle', [task('a', 'done')]), same), 'All done.')
  assert.equal(summaryLine(bot('idle', [], '', null), same), null, 'the surface says where the bot works')
  const hant = (text: string) => ({ '{count} working': '{count} 進行中', '{count} waiting': '{count} 等待中', 'You: {text}': '你：{text}' })[text] ?? text
  assert.equal(summaryLine(bot('idle', work), hant), '2 進行中 · 1 等待中')
  assert.equal(summaryLine({ ...bot('idle', [], '', 'You: hi'), lastMine: true }, hant), '你：hi')
  assert.equal(summaryLine(bot('idle', [], '', 'You: hi'), hant), 'You: hi', "a bot's own words stay as written")
})

test('only a task held by the usage guard can start anyway', () => {
  const usage = { kind: 'usage', ahead: 0, agent: 'Claude Code' } as const
  const bot = { slowNearLimit: true }
  assert.equal(waitsForUsage(bot, task('a', 'waiting', { wait: usage })), true)
  assert.equal(waitsForUsage({ slowNearLimit: false }, task('a', 'waiting', { wait: usage })), true, 'the guard was on as it waited')
  assert.equal(waitsForUsage({ slowNearLimit: null }, task('a', 'waiting', { wait: usage })), false, 'a host without the setting')
  assert.equal(waitsForUsage(bot, task('a', 'waiting', { wait: { kind: 'next', ahead: 0 } })), false)
  assert.equal(waitsForUsage(bot, task('a', 'waiting')), false, 'no reason from the host')
  assert.equal(waitsForUsage(bot, task('a', 'working', { wait: usage })), false, 'it started already')
})

test('a waiting task says why it waits', () => {
  const waiting = (change: Partial<WorkTask>) => task('a', 'waiting', change)
  assert.equal(waitText(waiting({ wait: { kind: 'next', ahead: 0 } }), same), 'Next up')
  assert.equal(waitText(waiting({ wait: { kind: 'behind', ahead: 3 } }), same), '3 ahead')
  assert.equal(waitText(waiting({ wait: { kind: 'after', ahead: 0 } }), same), 'Follows what it works on')
  assert.equal(waitText(waiting({ wait: { kind: 'usage', ahead: 0, agent: 'Claude Code' } }), same), 'Waiting: Claude Code usage near limit')
  assert.equal(waitText(waiting({ wait: { kind: 'usage', ahead: 0 } }), same), 'Waiting: usage near limit', 'an older host names no agent')
  const hant = (text: string) => (text === 'Waiting: {agent} usage near limit' ? '等待中：{agent} 用量接近上限' : text)
  assert.equal(waitText(waiting({ wait: { kind: 'usage', ahead: 0, agent: 'Codex' } }), hant), '等待中：Codex 用量接近上限')
  assert.equal(waitText(waiting({ wait: { kind: 'next', ahead: 0 }, cutIn: true }), same), 'Was cut in on; starts again')
  assert.equal(waitText(waiting({}), same), 'Waiting', 'no reason from the host')
  assert.equal(waitText(waiting({ wait: { kind: 'behind', ahead: 2 } }), (text) => (text === '{count} ahead' ? '前面還有 {count} 件' : text)), '前面還有 2 件')
})

test("how a task stands is why it waits, what its thread does, or how it ended", () => {
  assert.equal(taskLine(task('a', 'waiting', { wait: { kind: 'next', ahead: 0 } }), same), 'Next up')
  assert.equal(taskLine(task('a', 'working', { activity: 'Reading' }), same), 'Reading')
  assert.equal(taskLine(task('a', 'working'), same), 'Working')
  // Between turns its host says what its thread does; a turn's own activity says more.
  const phased = (phase: string, awaiting?: string) =>
    taskLine(normalizeWork([{ id: 'p', status: 'working', activity: 'Reading', phase, awaiting }])[0], same)
  assert.equal(phased('background'), 'In the background')
  assert.equal(phased('awaiting', 'chat'), "Waiting for the chat's answer")
  assert.equal(phased('awaiting', 'thread'), 'Waiting for another thread')
  assert.equal(phased('awaiting', 'bot'), 'Waiting for another bot')
  assert.equal(phased('awaiting', 'resend'), 'Waiting to resend')
  assert.equal(phased('settling'), 'Writing its report')
  assert.equal(phased('turn'), 'Reading')
  assert.equal(phased('future'), 'Reading', 'a phase this app does not know says what it did before')
  assert.equal(taskLine(task('a', 'needsYou', { activity: 'Reading' }), same), 'Needs you')
  assert.equal(taskLine(task('a', 'done', { result: 'All green.' }), same), 'Done')
  assert.equal(taskLine(task('a', 'failed', { result: 'The agent is signed out.' }), same), 'The agent is signed out.')
  assert.equal(taskLine(task('a', 'failed', { result: 'This step took too long' }), (words) => `<${words}>`), '<This step took too long>', "why it didn't finish is the computer's")
  assert.equal(taskLine(task('a', 'failed'), same), 'Failed')
  assert.equal(taskLine(task('a', 'stopped'), same), 'Stopped')
  assert.deepEqual((['waiting', 'working', 'needsYou', 'done', 'failed', 'stopped'] as const).map(workStatusWord), ['Waiting', 'Working', 'Needs you', 'Done', 'Failed', 'Stopped'])
})

test('the timeline groups tasks into Threads, the Event box and Recent, each in its order', () => {
  // As the host sends them: live and waiting in dispatch order, then the ended ones, newest first.
  const work = [task('w1', 'working'), task('n1', 'needsYou'), task('w2', 'working'), task('q1', 'waiting'), task('q2', 'waiting'), task('s', 'stopped'), task('d', 'done'), task('f', 'failed')]
  const sections = workSections(work, 4)
  assert.deepEqual(ids(sections.threads), ['n1', 'w1', 'w2'], 'what needs the user comes first')
  assert.deepEqual([sections.atOnce, sections.free], [4, 1], '3 / 4: one thread is free')
  assert.deepEqual(ids(sections.box), ['q1', 'q2'], 'in the order they will be taken')
  assert.deepEqual(ids(sections.recent), ['s', 'd', 'f'])
  const lowered = workSections(work, 1)
  assert.deepEqual([lowered.threads.length, lowered.atOnce, lowered.free], [3, 1, 0], '3 / 1 right after the ceiling was lowered, and none free')
  assert.deepEqual(workSections([], 2), { threads: [], outside: [], inUse: 0, atOnce: 2, free: 2, box: [], recent: [] })
  assert.deepEqual(workSections([], null), { threads: [], outside: [], inUse: 0, atOnce: 3, free: 3, box: [], recent: [] }, 'a host that names no ceiling counts 3')
})

test('Threads show with work or a group chat, and a row to show', () => {
  const mine = [task('u', 'working', { seat: false })]
  const waiting = [task('w', 'waiting')]
  assert.equal(showsThreads(workSections([], 3), false), false, 'an idle bot has no Threads')
  assert.equal(showsThreads(workSections([], 3), true), true, 'a group chat alone shows them')
  assert.equal(showsThreads(workSections([], 'unlimited'), true), true)
  assert.equal(showsThreads(workSections(mine, 'unlimited'), false), true, 'a thread outside the limit alone')
  assert.equal(showsThreads(workSections(waiting, 'unlimited'), false), false, 'no row to show')
  assert.equal(showsThreads(workSections(waiting, 2), false), true, 'its free seats')
})

test('threads that take no seat are listed outside the limit, the seated ones in Threads', () => {
  const work = [task('b', 'working', { seat: true }), task('u', 'working', { seat: false }), task('m', 'needsYou', { seat: false }), task('q', 'waiting', { seat: false }), task('d', 'done', { seat: false })]
  const sections = workSections(work, 3)
  assert.deepEqual(ids(sections.threads), ['b'])
  assert.deepEqual(ids(sections.outside), ['m', 'u'], 'live ones only, what needs the user first')
  assert.deepEqual([sections.inUse, sections.free], [1, 2], 'they leave the seats free')
})

test('group chats keep the rows this app can read, and say what they do', () => {
  const rows = normalizeGroupChats([{ group: 'g1', status: 'working', activity: 'Reading', startedAt: 5 }, { group: 'g2', status: 'needsYou' }, { group: 'g3', status: 'paused' }, { status: 'working' }, null])
  assert.deepEqual(rows, [{ group: 'g1', status: 'working', activity: 'Reading', startedAt: 5 }, { group: 'g2', status: 'needsYou', activity: '', startedAt: null }], 'a newer status and a row without its group are left out')
  assert.deepEqual(normalizeGroupChats(undefined), [], 'none from an older host')
  const tr = (text: string) => `«${text}»`
  assert.deepEqual(rows.map((r) => groupChatLine(r, tr)), ['«Reading»', '«Needs you»'])
  assert.equal(groupChatLine({ ...rows[0], activity: '' }, tr), '«Replying in the group»')
})

test('the seats in use are what the host says', () => {
  // A thread waiting on the user keeps its seat: both take one, none is free, and the first in line may cut in.
  const now = [task('w1', 'working', { seat: true }), task('n1', 'needsYou', { seat: true }), task('q1', 'waiting', { seat: false })]
  const full = workSections(now, 2)
  assert.deepEqual([full.threads.length, full.inUse, full.free], [2, 2, 0], '2 / 2, no Free row')
  assert.equal(canCutIn(now, 2), true)
  // An older host that lent the asking thread's seat says so, and is believed.
  const work = [task('w1', 'working', { seat: true }), task('n1', 'needsYou', { seat: false }), task('q1', 'waiting', { seat: false })]
  const sections = workSections(work, 2)
  assert.deepEqual([sections.threads.length, sections.inUse, sections.free], [1, 1, 1], '1 / 2: the one asking the user holds no seat')
  assert.deepEqual(ids(sections.outside), ['n1'], 'so it is listed outside the seats')
  assert.equal(canCutIn(work, 2), false, 'a seat is free, so nothing has to give way')
  assert.equal(canCutIn(work, 1), true)
  const old = [task('w1', 'working'), task('n1', 'needsYou'), task('q1', 'waiting')]
  assert.deepEqual([workSections(old, 2).inUse, canCutIn(old, 2)], [2, true], 'an older host says nothing: every live task takes one')
  assert.equal(normalizeWork([{ id: 'a', status: 'needsYou', seat: false }])[0]!.seat, false)
})

test('the first in line can cut in only when every thread is busy', () => {
  const work = [task('a', 'working'), task('b', 'needsYou'), task('c', 'waiting')]
  assert.equal(canCutIn(work, 2), true)
  assert.equal(canCutIn(work, 1), true, 'the ceiling was lowered under what runs')
  assert.equal(canCutIn(work, 3), false)
  assert.equal(canCutIn([task('c', 'waiting')], 1), false, 'nothing works, so nothing gives way')
  assert.equal(canCutIn([task('a'), task('b')], 2), false, 'nothing waits')
  assert.equal(canCutIn(work, null), false, 'a host that names no ceiling counts 3')
  assert.equal(canCutIn([task('x'), ...work], null), true)
  for (const kind of ['after', 'usage'] as const) {
    const held = task('c', 'waiting', { wait: { kind, ahead: 1 } })
    assert.equal(canCutIn([task('a'), held], 1), false, `${kind}: a freed thread wouldn't start it`)
  }
})

test('the Threads page puts what needs the user on top, groups the rest as chosen, and counts what is worked on', () => {
  const at = (id: string, status: WorkStatus, createdAt: number, change: Partial<WorkTask> = {}) => task(id, status, { createdAt, origin: 'user', ...change })
  const roster = [
    { ref: 'idle', bot: { name: 'Idle', cwd: '/w/idle', work: [] } },
    { ref: 'code', bot: { name: 'Code', cwd: '/w/code', work: [
      at('a', 'done', 1, { folder: '/w/code' }),
      at('b', 'working', 5, { folder: '/w/other' }),
      at('c', 'done', 3, { folder: '/w/code/.wt/fix', worktree: { branch: 'fix', path: '/w/code/.wt/fix' } }),
      at('d', 'needsYou', 2),
    ] } },
    { ref: 'ops', bot: { name: 'Ops', cwd: '/w/ops', work: [
      at('e', 'failed', 4, { title: 'Check in', source: { kind: 'routine', id: 'r1' } }),
      at('f', 'done', 6, { title: 'Check in', source: { kind: 'routine', id: 'r1' } }),
      at('g', 'working', 7),
    ] } },
  ]
  const shape = (grouping: ThreadGrouping) => {
    const all = threadSections(roster, grouping, (of) => of.ref)
    return [ids(all.needsYou.map((r) => r.task)), all.groups.map((g) => `${g.kind}:${g.title}=${ids(g.rows.map((r) => r.task)).join('')}`), ids(all.recent.map((r) => r.task))]
  }
  // By folder: work outside its bot's own folder under that folder (a worktree of it is the bot's), a routine's runs under it.
  assert.deepEqual(shape('folder'), [['d'], ['routine:Check in=fe', 'folder:other=b'], ['g', 'c', 'a']])
  // By bot: a group each, in the bot list's order, a bot without work left out.
  assert.deepEqual(shape('bot'), [['d'], ['bot:Code=bca', 'bot:Ops=gfe'], []])
  assert.deepEqual(shape('none'), [['d'], [], ['g', 'f', 'b', 'e', 'c', 'a']])
  // By computer: a group each, in the order the computers come.
  const computers = threadSections(roster, 'computer', (of) => of.ref, (of) => (of.ref === 'ops' ? 'Mini' : 'Mac'))
  assert.deepEqual(computers.groups.map((g) => `${g.title}=${ids(g.rows.map((r) => r.task)).join('')}`), ['Mac=bca', 'Mini=gfe'])
  // Threads without a bot each in the folder Codync made for it: one "Own folder" group, not one per folder.
  const alone = [{ ref: 'box', bot: { name: 'Agents', cwd: '/home', work: [
    at('x', 'done', 1, { folder: '/home/.codync/threads/1', ownFolder: true }),
    at('y', 'done', 2, { folder: '/home/.codync/threads/2', ownFolder: true }),
    at('z', 'done', 3, { folder: '/w/site' }),
  ] } }]
  assert.deepEqual(threadSections(alone, 'folder', (of) => of.ref).groups.map((g) => `${g.key}=${g.title}=${ids(g.rows.map((r) => r.task)).join('')}`), ['folder:/w/site=site=z', 'folder:own=Own folder=yx'])
  // By bot: every computer's threads without a bot in one "No bot" group, newest first, where the first box comes.
  const boxes = [
    roster[1]!,
    { ref: 'mac/box', bot: { name: 'Agents', cwd: '/home', plain: true, work: [at('m1', 'done', 1), at('m2', 'working', 8)] } },
    { ref: 'mini/box', bot: { name: 'Agents', cwd: '/home', plain: true, work: [at('n1', 'done', 3)] } },
  ]
  assert.deepEqual(threadSections(boxes, 'bot', (of) => of.ref).groups.map((g) => `${g.key}=${g.title}=${ids(g.rows.map((r) => r.task)).join('')}`), ['bot:code=Code=bca', `${NO_BOT_GROUP}=No bot=m2n1m1`])
  // By status: Needs you stays the top section; below it unseen (a failed run too), working, waiting, the rest, newest first in each.
  const mixed = [{ ref: 'x', bot: { name: 'X', work: [at('u', 'failed', 1, { dot: 'failed' }), at('w', 'working', 2), at('q', 'waiting', 3), at('n', 'needsYou', 4), at('z', 'done', 5), at('y', 'stopped', 6)] } }]
  const byStatus = threadSections(mixed, 'status', (of) => of.ref)
  assert.deepEqual([ids(byStatus.needsYou.map((r) => r.task)), byStatus.byStatus.map((g) => `${g.group}=${ids(g.rows.map((r) => r.task)).join('')}`), byStatus.groups.length, byStatus.recent.length],
    [['n'], ['unread=u', 'working=w', 'waiting=q', 'rest=yz'], 0, 0])
})

test('Group by status puts a bot under needs you, unread, working or the rest: the first that holds', () => {
  const bot = (status: string, change: Partial<Parameters<typeof botStatusGroup>[0]> = {}) => botStatusGroup({ status, outside: null, dot: null, work: [], ...change })
  assert.deepEqual([bot('needsYou'), bot('working', { dot: 'needsYou' }), bot('idle', { work: [task('t', 'needsYou')] }), bot('idle', { outside: { status: 'needsYou', startedAt: 1 } })], ['needsYou', 'needsYou', 'needsYou', 'needsYou'])
  assert.deepEqual([bot('working', { dot: 'unread' }), bot('failed', { dot: 'failed' })], ['unread', 'unread'], 'something unseen comes before working')
  assert.deepEqual([bot('working'), bot('idle', { work: [task('t', 'working')] }), bot('idle'), bot('failed')], ['working', 'working', 'rest', 'rest'])
})

test("a bot-started thread's status shows only where its computer says so: not under Needs you, nor grouped by it", () => {
  const roster = [{ ref: 'ops', bot: { name: 'Ops', cwd: '/w/ops', work: [
    task('mine', 'done', { createdAt: 3, origin: 'user' }),
    task('asks', 'needsYou', { createdAt: 1 }),
    task('runs', 'working', { createdAt: 2 }),
  ] } }]
  const off = threadSections(roster, 'none', (of) => of.ref)
  assert.deepEqual(ids(off.needsYou.map((r) => r.task)), [], 'its card reaches the user through its bot\'s chat')
  assert.deepEqual(ids(off.recent.map((r) => r.task)), ['mine', 'runs', 'asks'], 'ranked as ended: newest first')
  assert.deepEqual(off.recent.map((r) => r.shown), [true, false, false])
  assert.deepEqual(threadSections(roster, 'status', (of) => of.ref).byStatus.map((g) => `${g.group}=${ids(g.rows.map((r) => r.task)).join(',')}`), ['rest=mine,runs,asks'], 'nor grouped by it')
  const on = threadSections(roster, 'status', (of) => of.ref, undefined, false, () => true)
  assert.deepEqual(ids(on.needsYou.map((r) => r.task)), ['asks'])
  assert.deepEqual(on.byStatus.map((g) => `${g.group}=${ids(g.rows.map((r) => r.task)).join(',')}`), ['working=runs', 'rest=mine'])
})

test("outside its chat a bot stands as the host says, and as its chat does on an older host", () => {
  const stands = (status: string, outside: { status: string; startedAt: number | null } | null = null) => outsideStatus({ status, outside })
  // The host's word wins, whatever the chat looks like here.
  assert.equal(stands('idle', { status: 'working', startedAt: 5 }), 'working', 'a report the chat has not taken yet')
  assert.equal(stands('working', { status: 'needsYou', startedAt: 5 }), 'needsYou')
  assert.equal(stands('working', { status: 'idle', startedAt: null }), 'idle')
  // A host before `outside`: the chat's own status.
  assert.equal(stands('needsYou'), 'needsYou')
  assert.equal(stands('working'), 'working')
  assert.equal(stands('error'), 'error')
  assert.equal(stands('idle'), 'idle')
  // The tray's working mark.
  assert.equal(worksOutside({ status: 'idle', outside: { status: 'working', startedAt: 1 } }), true)
  assert.equal(worksOutside({ status: 'idle', outside: { status: 'needsYou', startedAt: 1 } }), true)
  assert.equal(worksOutside({ status: 'working', outside: { status: 'idle', startedAt: null } }), false)
  assert.equal(worksOutside({ status: 'working', outside: null }), true)
  assert.equal(worksOutside({ status: 'failed', outside: null }), false)
})

test('a bot says how it stands outside its chat, whether its threads get worktrees, and a task its worktree', () => {
  const old = normalizeBot({ id: 'b' })
  assert.deepEqual([old.outside, old.threadWorktrees, old.gitRepo], [null, null, false])
  assert.equal('threadWorktrees' in JSON.parse(JSON.stringify(draftOf(old))), false, 'a save leaves the setting out for a host without it')
  const bot = normalizeBot({ id: 'b', outside: { status: 'working', startedAt: 7 }, threadWorktrees: false, gitRepo: true })
  assert.deepEqual(bot.outside, { status: 'working', startedAt: 7 })
  assert.deepEqual([bot.threadWorktrees, bot.gitRepo, draftOf(bot).threadWorktrees], [false, true, false])
  assert.equal(normalizeBot({ id: 'b', outside: {} as never }).outside, null)
  const [own, none] = normalizeWork([
    { id: 'a', status: 'working', worktree: { branch: 'codync/fix-login', path: '/home/u/.codync/worktrees/b/a' } },
    { id: 'c', status: 'working' },
  ])
  assert.deepEqual(own!.worktree, { branch: 'codync/fix-login', path: '/home/u/.codync/worktrees/b/a' })
  assert.equal(none!.worktree, null)
})

test('a task says where it came from when the bot did not add it', () => {
  const sources = normalizeWork([
    { id: 'a', status: 'working' },
    { id: 'b', status: 'working', source: { kind: 'routine', id: 'r1' } },
    { id: 'c', status: 'working', source: { kind: 'request', id: 'bot-2' } },
    { id: 'd', status: 'working', source: { kind: 'request' } },
    { id: 'e', status: 'working', source: { kind: 'webhook', id: 'x' } },
  ]).map((t) => t.source)
  assert.deepEqual(sources, [null, { kind: 'routine', id: 'r1' }, { kind: 'request', id: 'bot-2' }, { kind: 'request', id: null }, null])
})

test("try again is not offered on another bot's request, and a routine's run or a request never gives way", () => {
  const routine = { kind: 'routine', id: 'r1' } as const
  const request = { kind: 'request', id: 'bot-2' } as const
  // Try again: failed or stopped, the bot's own or a routine's.
  assert.equal(canRetry(task('a', 'failed')), true)
  assert.equal(canRetry(task('a', 'stopped')), true)
  assert.equal(canRetry(task('a', 'stopped', { source: routine })), true, 'it runs the routine again')
  assert.equal(canRetry(task('a', 'failed', { source: request })), false)
  assert.equal(canRetry(task('a', 'stopped', { source: { kind: 'request', id: null } })), false)
  for (const status of ['waiting', 'working', 'needsYou', 'done'] as const) assert.equal(canRetry(task('a', status)), false, status)
  // Giving way: live, and the bot's own.
  assert.equal(givesWay(task('a', 'working')), true)
  assert.equal(givesWay(task('a', 'needsYou')), true)
  assert.equal(givesWay(task('a', 'waiting')), false)
  assert.equal(givesWay(task('a', 'working', { source: routine })), false)
  assert.equal(givesWay(task('a', 'needsYou', { source: request })), false)
  // A host that says which hold a seat: only those give way, never a thread the user started.
  assert.equal(givesWay(task('a', 'working', { seat: true })), true)
  assert.equal(givesWay(task('a', 'working', { seat: false })), false, "the user's thread")
  assert.equal(canCutIn([task('a', 'working', { seat: false }), task('b', 'working', { seat: true }), task('w', 'waiting', { wait: { kind: 'next', ahead: 0 } })], 1), true)
  assert.equal(canCutIn([task('a', 'working', { seat: false }), task('w', 'waiting', { wait: { kind: 'next', ahead: 0 } })], 1), false, 'only a thread the user started works')
  // Cut in is offered only when some live task may give way.
  const waiting = task('w', 'waiting', { wait: { kind: 'next', ahead: 0 } })
  assert.equal(canCutIn([task('a', 'working', { source: routine }), task('b', 'working', { source: request }), waiting], 2), false)
  assert.equal(canCutIn([task('a', 'working', { source: routine }), task('b', 'working'), waiting], 2), true)
  assert.equal(canCutIn([task('a', 'working'), { ...waiting, source: routine }], 1), true, 'a routine task may cut in itself')
})

test("a routine's run is renamed only where the host's runs take messages, and another bot's request never", () => {
  // On a host whose routine runs take messages, then on an older one.
  const renamed = (source: WorkTask['source']) => [true, false].map((runsTalk) => canRename(task('a', 'done', { source }), runsTalk))
  assert.deepEqual(renamed(null), [true, true], "the bot's own and the user's")
  assert.deepEqual(renamed({ kind: 'routine', id: 'r1' }), [true, false], 'a host before 2.63.0 refuses it')
  assert.deepEqual(renamed({ kind: 'request', id: 'bot-2' }), [false, false], 'its owner named it')
})

test('a task that needs the user is asked what the card its host names asks', () => {
  const tr = (text: string) => (text === 'Needs {agent} sign-in' ? '需要登入 {agent}' : text)
  const work = normalizeWork([
    { id: 'a', status: 'needsYou', card: { id: 'e1', title: 'npm test' } },
    { id: 'b', status: 'needsYou', card: { id: 'e2', agent: 'Kimi Code' } },
    { id: 'c', status: 'needsYou', card: { id: 'e3', tool: 'GitHub · Create pull request' } },
    { id: 'd', status: 'needsYou' },
  ])
  assert.deepEqual(work.map((t) => t.card && cardAsk(t.card, tr)), ['npm test', '需要登入 Kimi Code', 'GitHub · Create pull request', undefined])
})

test('the host says which threads take a message, and a read-only one says whose it is', () => {
  const [own, old] = normalizeWork([{ id: 'a', status: 'working', talk: true, talkFiles: true }, { id: 'b', status: 'working' }])
  assert.equal(own!.talk, true)
  assert.equal(own!.talkFiles, true)
  assert.equal(old!.talk, false, 'a host from before threads names none')
  assert.equal(old!.talkFiles, false, 'nor files')
  assert.equal(readOnlyReason(task('a', 'working', { talk: true }), false), null)
  const run = task('a', 'working', { source: { kind: 'routine', id: 'r1' } })
  assert.equal(readOnlyReason(run, false), "Read only: a routine's run", 'an older host')
  assert.equal(readOnlyReason(run, true), null, "a run that takes messages and has no thread yet says nothing")
  assert.equal(readOnlyReason(task('a', 'done', { source: { kind: 'request', id: null } }), true), "Read only: another bot's request")
  assert.equal(readOnlyReason(task('a', 'done'), false), null, "the bot's own task that takes none has nothing to explain")
})

test('a task says where its thread works: its branch in a worktree, else its folder with home as ~', () => {
  const worktree = { branch: 'codync/fix-login', path: '/Users/u/.codync/worktrees/b/a' }
  assert.equal(whereLine(task('a'), '/Users/u'), null, 'no thread has taken it')
  assert.equal(normalizeWork([{ id: 'a', status: 'working', folder: '' }])[0]!.folder, null)
  assert.deepEqual(whereLine(task('a', 'working', { folder: '/Users/u/code/app' }), '/Users/u'), { kind: 'folder', text: '~/code/app' })
  assert.deepEqual(whereLine(task('a', 'working', { folder: '/Users/u' }), '/Users/u/'), { kind: 'folder', text: '~' })
  assert.deepEqual(whereLine(task('a', 'working', { folder: '/Users/uma/app' }), '/Users/u'), { kind: 'folder', text: '/Users/uma/app' }, 'another folder that only starts the same')
  assert.deepEqual(whereLine(task('a', 'working', { folder: '/srv/app' }), '/Users/u'), { kind: 'folder', text: '/srv/app' })
  assert.deepEqual(whereLine(task('a', 'working', { folder: '/srv/app' }), ''), { kind: 'folder', text: '/srv/app' }, 'a computer that names no home')
  assert.deepEqual(whereLine(task('a', 'working', { folder: 'C:\\Users\\u\\code\\app' }), 'C:\\Users\\u'), { kind: 'folder', text: '~\\code\\app' })
  assert.deepEqual(whereLine(task('a', 'working', { folder: `${worktree.path}/web`, worktree }), '/Users/u'), { kind: 'branch', text: 'codync/fix-login' })
  const own = normalizeWork([{ id: 'a', status: 'working', folder: '/Users/u/.codync/threads/1', ownFolder: true }])[0]!
  assert.deepEqual(whereLine(own, '/Users/u'), { kind: 'own', text: 'Own folder' }, 'the folder Codync made, not its path')
  assert.equal(wherePath(own), '/Users/u/.codync/threads/1', 'its path is still what the line copies')
  assert.equal(normalizeWork([{ id: 'a', status: 'working', folder: '/x' }])[0]!.ownFolder, false, 'an older host')
  const [remote, made, bad] = normalizeWork([
    { id: 'r', status: 'working', folder: '/Users/u/bot', remote: { computer: 'vps', path: '/srv/app' } },
    { id: 'm', status: 'working', remote: { computer: 'vps', path: '/srv/app', worktree: true, made: { path: '/srv/.wt/a', cwd: '/srv/.wt/a/web', branch: 'codync/a' } } },
    { id: 'b', status: 'working', folder: '/x', remote: { computer: 'vps' } },
  ])
  assert.deepEqual(whereLine(remote!, '/Users/u'), { kind: 'folder', text: 'vps:/srv/app' }, 'another computer\'s folder, not the bot\'s here')
  assert.equal(wherePath(remote!), 'vps:/srv/app')
  assert.deepEqual(whereLine(made!, '/Users/u'), { kind: 'folder', text: 'vps:/srv/.wt/a/web' }, 'the worktree made there')
  assert.equal(bad!.remote, null, 'a remote without its path is none')
  assert.equal(normalizeWork([{ id: 'a', status: 'working', folder: '/x' }])[0]!.remote, null, 'an older host')
  const [chosen, plain, older] = normalizeWork([
    { id: 'm', status: 'working', model: { id: 'gpt-5', options: { effort: 'high', bad: 3 } }, loginProfile: 'work' },
    { id: 'd', status: 'waiting', model: { id: null, options: {} }, loginProfile: '' },
    { id: 'o', status: 'working' },
  ])
  assert.deepEqual([chosen!.model, chosen!.loginProfile], [{ id: 'gpt-5', options: { effort: 'high' } }, 'work'], 'a setting that is not text is left out')
  assert.deepEqual([plain!.model, plain!.loginProfile], [{ id: null, options: {} }, undefined], "the agent's default model, on its default login")
  assert.ok(!('model' in older!) && !('loginProfile' in older!), 'a host before threadModel names neither')
  // What the line copies is the thread's own folder, which is inside the worktree.
  assert.equal(wherePath(task('a', 'working', { folder: `${worktree.path}/web`, worktree })), `${worktree.path}/web`)
  assert.equal(wherePath(task('a', 'working', { worktree })), worktree.path, 'a host that names no folder')
  assert.equal(wherePath(task('a')), null)
})

test("Settings says whether the bot's folder is a git repository, or that git is missing", () => {
  assert.equal(gitState(normalizeBot({ id: 'b', gitRepo: true })), 'repo', 'a host that does not say counts as having git')
  assert.equal(gitState(normalizeBot({ id: 'b', gitRepo: false, gitInstalled: true })), 'none')
  assert.equal(gitState(normalizeBot({ id: 'b', gitRepo: false, gitInstalled: false })), 'missing')
  assert.equal(gitState({ gitRepo: true, gitInstalled: false }), 'missing')
})

test("a thread's transcript folds what the host told the thread first, and leaves out what the user took back", () => {
  const entry = (id: string, kind: Entry['kind'], data: Entry['data']): Entry => ({ id, seq: 1, botId: 'thread-1', rev: 1, kind, turn: 1, data, createdAt: 0, updatedAt: 0 })
  const brief = entry('e1', 'user', { text: 'Audit\n\nHOLD', from: 'host' })
  const again = entry('e5', 'user', { text: 'A new brief', from: 'host' })
  const typed = entry('e3', 'user', { text: 'also the tests', status: 'queued' })
  const { told, rest } = threadEntries([brief, entry('e2', 'tool', { title: 'ls' }), typed, entry('e4', 'user', { text: 'never mind', status: 'cancelled', removed: true }), again])
  assert.equal(told, brief)
  assert.deepEqual(rest.map((e) => e.id), ['e2', 'e3', 'e5'], 'what it is told later stays in its place')
  assert.deepEqual(threadEntries([typed]), { told: null, rest: [typed] })
  const sibling = entry('e0', 'user', { text: 'I split auth.rs.', from: 'host', fromThread: { taskId: 't7', title: 'Refactor' } })
  assert.deepEqual(threadEntries([sibling]), { told: null, rest: [sibling] }, "another thread's message is never the brief")
  const app = entry('e9', 'user', { text: 'Fix login', mcp: { label: 'Cursor', client: 'c' } })
  assert.deepEqual(threadEntries([app]), { told: null, rest: [app] }, "nor is an outside app's")
  const answer = entry('e8', 'user', { text: 'Use returnTo.', from: 'host', relay: true })
  assert.deepEqual(threadEntries([typed, answer]), { told: null, rest: [typed, answer] }, "nor the chat's answer to a thread the user started")
  const reply = { ...answer, data: { ...answer.data, relay: undefined, botReply: true } }
  assert.deepEqual(threadEntries([typed, reply]), { told: null, rest: [typed, reply] }, "nor another bot's")
  assert.deepEqual(threadEntries([]), { told: null, rest: [] })
})

test("a thread shows what it put in the chat where it came", () => {
  const entry = (id: string, kind: Entry['kind'], data: Entry['data'], createdAt = 0, botId = 'b'): Entry => ({ id, seq: 1, botId, rev: 1, kind, turn: 1, data, createdAt, updatedAt: 0 })
  const thread = { id: 'thread-1', title: 'Fix login' }
  const own = [entry('t1', 'tool', { title: 'ls' }, 10, 'thread-1'), entry('t2', 'agent', { text: 'Done', final: true }, 30, 'thread-1')]
  const chat = [
    entry('c1', 'agent', { text: 'log.txt', final: true, files: [], thread }, 5),
    entry('c2', 'permission', { status: 'allowed', title: 'npm test', thread }, 20),
    entry('c3', 'permission', { status: 'pending', title: "another thread's", thread: { id: 'thread-2', title: 'Docs' } }, 21),
    entry('c4', 'agent', { text: "the chat's own", final: true }, 22),
    entry('c5', 'notice', { status: 'pending', decision: true, question: 'Which?', thread }, 30),
  ]
  assert.deepEqual(threadEntries(own, chat, 'thread-1').rest.map((e) => e.id), ['c1', 't1', 'c2', 't2', 'c5'], 'answered cards too; the thread first at the same moment')
  assert.deepEqual(threadEntries(own, chat, 'thread-9').rest.map((e) => e.id), ['t1', 't2'])
})

test("the card a thread waits on is its last row, however much it wrote after asking", () => {
  const entry = (id: string, kind: Entry['kind'], data: Entry['data'], createdAt = 0, botId = 'b'): Entry => ({ id, seq: 1, botId, rev: 1, kind, turn: 1, data, createdAt, updatedAt: 0 })
  const thread = { id: 'thread-1', title: 'Fix login' }
  const asked = entry('card', 'notice', { status: 'pending', decision: true, question: 'Which?', thread }, 20)
  const own = [entry('t1', 'tool', { title: 'ls' }, 10, 'thread-1'), entry('t2', 'agent', { text: 'Asked; going on', final: true }, 30, 'thread-1')]
  assert.deepEqual(threadEntries(own, [asked], 'thread-1', 'card').rest.map((e) => e.id), ['t1', 't2', 'card'])
  const answered = { ...asked, data: { ...asked.data, status: 'answered' } }
  assert.deepEqual(threadEntries(own, [answered], 'thread-1', 'card').rest.map((e) => e.id), ['t1', 'card', 't2'], 'an answered card stays where it came')
})


test('a thread shows the agent it runs on, else the one it started on, else its bot\'s', () => {
  const [on, waiting, started] = normalizeWork([{ id: 'a', status: 'working', runsOn: 'codex' }, { id: 'b', status: 'waiting' }, { id: 'c', status: 'working', agent: 'gemini' }])
  const bot = { backend: 'claude' }
  assert.deepEqual([on, waiting, started].map((t) => agentOf(t, bot)), ['codex', 'claude', 'gemini'])
  assert.equal(agentOf(waiting, { ...bot, plain: true }), null, 'the box of threads without a bot has no agent of its own')
})

test('a thread an outside app started names it, and an older host says nothing', () => {
  const [mine, other] = normalizeWork([
    { id: 'a', status: 'working', startedBy: { label: 'Laptop agent', client: 'c1', level: 'ask' } },
    { id: 'b', status: 'done' },
  ])
  assert.equal(mine?.startedBy, 'Laptop agent')
  assert.equal(startedByLine(mine!, (t) => t), 'Started by Laptop agent (MCP)')
  assert.equal(startedByLine(other!, (t) => t), null)
})

test('a task a bot started in a group chat names the group, and one without a readable group says nothing', () => {
  const [fromGroup, plain, broken] = normalizeWork([
    { id: 'a', status: 'working', group: { id: 'g1', name: 'Launch crew' } },
    { id: 'b', status: 'done' },
    { id: 'c', status: 'done', group: { name: 'No id' } },
  ])
  assert.deepEqual(fromGroup?.group, { id: 'g1', name: 'Launch crew' })
  assert.equal(groupLine(fromGroup!, (t) => (t === 'From group {name}' ? '來自群組 {name}' : t)), '來自群組 Launch crew')
  assert.equal(groupLine(plain!, (t) => t), null)
  assert.equal(groupLine(fromGroup!, (t) => t, true), 'From conversation Launch crew')
  assert.equal(broken?.group, undefined)
})

test("a thread's context reads as sent, one without a window or unreadable is left out, and says its tokens", () => {
  const [a, b, c, d] = normalizeWork([
    { id: 'a', status: 'done', context: { used: 176000, size: 200000 } },
    { id: 'b', status: 'done', context: { used: 5, size: 0 } },
    { id: 'c', status: 'done', context: 'full' },
    { id: 'd', status: 'done' },
  ])
  assert.deepEqual(a?.context, { used: 176000, size: 200000 })
  assert.equal(contextPercent(a!.context!), 88)
  assert.equal(contextLine(a!.context!, same), '88% full · 176k of 200k tokens')
  assert.deepEqual([b, c, d].map((t) => t?.context), [undefined, undefined, undefined])
})

test("a thread's ring reads the plan the host picked, and one it can't read is left out", () => {
  const [a, b, c, d] = normalizeWork([
    { id: 'a', status: 'working', plan: { id: 'seven_day', label: 'Weekly', percent: 42, level: 'low', resetsAt: 5 } },
    { id: 'b', status: 'working', plan: { id: 'five_hour', label: '5-hour', percent: 100, level: 'exhausted', outOfDate: true } },
    { id: 'c', status: 'working', plan: { id: 'x', label: 'X', percent: 1, level: 'newer' } },
    { id: 'd', status: 'working' },
  ])
  assert.deepEqual(a?.plan, { id: 'seven_day', label: 'Weekly', percent: 42, level: 'low', resetsAt: 5, outOfDate: false })
  assert.equal(planLine(a!.plan!, same), 'Weekly · 42% used')
  assert.deepEqual([b?.plan?.level, b?.plan?.outOfDate], ['exhausted', true])
  assert.equal(planLine(b!.plan!, same), 'Session · 100% used', 'named as the Usage page names it')
  assert.deepEqual([c?.plan, d?.plan], [undefined, undefined], 'a level from a newer host, or none: no ring')
})

test('a new thread without a bot starts on the last choice unless the user picked its agent, login, model or approvals', () => {
  const last = { backend: 'codex', loginProfile: '', model: { id: 'gpt-5', options: {} }, approval: { mode: 'approveAll' } }
  assert.deepEqual(withLastChoice({}, last), last)
  assert.deepEqual(withLastChoice({ cwd: '/p' }, last), { ...last, cwd: '/p' }, 'a folder is its own')
  const login = { backend: 'claude', loginProfile: 'work' }
  assert.deepEqual(withLastChoice(login, last), login, "another login keeps none of another agent's")
  assert.deepEqual(withLastChoice({ model: { id: 'opus', options: {} } }, last), { model: { id: 'opus', options: {} } })
})

test('a task waiting for a limit to reset says when it resends', () => {
  const at = new Date(2026, 9, 21, 15, 0).getTime()
  const now = new Date(2026, 9, 21, 10, 0).getTime()
  const [waiting] = normalizeWork([{ id: 'r', status: 'waiting', wait: { kind: 'limitReset', at } }])
  assert.deepEqual(waiting?.wait, { kind: 'limitReset', ahead: 1, at })
  const time = new Date(at).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
  assert.equal(waitText(waiting!, same, now), `Waiting: resends at ${time}`)
  assert.equal(waitText(task('n', 'waiting', { wait: { kind: 'limitReset', ahead: 1 } }), same, now), 'Waiting for a usage limit to reset', 'no time, no promise')
})

test("a thread on a fallback reads its step, head and the head's rest; a pick of its own reads as pinned", () => {
  const fallback = { step: 2, agent: 'codex', loginProfile: null, model: 'gpt', head: { agent: 'claude', loginProfile: 'w', model: 'opus' }, headRest: { until: 9, reason: 'usageLimit' }, headBack: false }
  const [onStep, pinned, plain, broken] = normalizeWork([
    { id: 'f', status: 'working', fallback },
    { id: 'p', status: 'working', pinned: true },
    { id: 'o', status: 'working' },
    { id: 'b', status: 'working', fallback: { agent: 'codex' } },
  ])
  assert.deepEqual(onStep?.fallback, fallback)
  assert.deepEqual(threadFallback(onStep!), { step: { backend: 'codex', loginProfile: null, model: 'gpt' }, head: { backend: 'claude', loginProfile: 'w', model: 'opus' }, headRest: { until: 9, reason: 'usageLimit' }, headBack: false })
  assert.equal(pinned?.pinned, true)
  assert.equal('pinned' in plain!, false)
  assert.equal(threadFallback(plain!), null)
  assert.equal('fallback' in broken!, false, 'one without its head is left out')
})

test("a plan thread's pending choice card is its last row; an answered one stays before what its answer made", () => {
  const entry = (id: string, kind: Entry['kind'], turn: number, data: Entry['data'] = {}): Entry => ({ id, seq: 1, botId: 'thread-1', rev: 1, kind, turn, data, createdAt: turn, updatedAt: 0 })
  const card = (id: string, turn: number) => entry(id, 'notice', turn, { decision: true, status: 'pending' })
  const order = (entries: Entry[]) => threadEntries(entries).rest.map((e) => e.id)
  assert.deepEqual(order([entry('u1', 'user', 1), card('c1', 1), entry('a1', 'agent', 1), entry('plan', 'notice', 1, { planDoc: { version: 1, title: 'Plan' } })]), ['u1', 'a1', 'plan', 'c1'])
  const answered = entry('c1', 'notice', 1, { decision: true, status: 'answered' })
  assert.deepEqual(order([answered, entry('n1', 'notice', 1, { planWork: ['w1'] }), entry('a1', 'agent', 1)]), ['c1', 'n1', 'a1'], 'an answered card stays before what its answer made')
})

test("the card a thread waits on is its task's card in the chat, else its own latest pending one, never a removed one", () => {
  const entry = (id: string, data: Entry['data'], createdAt: number, botId = 'thread-1'): Entry => ({ id, seq: 1, botId, rev: 1, kind: data.decision ? 'notice' : 'agent', turn: 1, data, createdAt, updatedAt: 0 })
  const thread = { id: 'thread-1', title: 'Fix login' }
  const shared = entry('shared', { decision: true, status: 'pending', thread }, 10, 'b')
  const own = entry('own', { decision: true, status: 'pending' }, 20)
  const later = entry('later', { decision: true, status: 'pending' }, 30)
  const reply = entry('reply', { text: 'Going on', final: true }, 40)
  const order = (mine: Entry[], chat: Entry[], cardId?: string) => threadEntries(mine, chat, 'thread-1', cardId).rest.map((e) => e.id)
  assert.deepEqual(order([own, reply], [shared], 'shared'), ['own', 'reply', 'shared'], "the task's card first")
  assert.deepEqual(order([own, later, reply], []), ['own', 'reply', 'later'], 'its own latest')
  assert.deepEqual(order([own, reply], [shared], 'gone'), ['shared', 'reply', 'own'], "a task card this app hasn't loaded yet: its own")
  const removed = entry('removed', { decision: true, status: 'pending', removed: true }, 35)
  assert.deepEqual(order([own, removed, reply], []), ['reply', 'own'], 'never a removed one')
})

test("a thread's permissions read as the host sends them, and as nothing from an older host", () => {
  const row = (extra: object) => normalizeWork([{ id: 't', title: 'Fix', status: 'working', ...extra }])[0]
  assert.deepEqual(row({ permissions: { mode: 'agent-full-access' } }).permissions, { mode: 'agent-full-access', own: false })
  assert.deepEqual(row({ permissions: { mode: null, own: true } }).permissions, { mode: null, own: true }, "the agent's default")
  assert.equal(row({}).permissions, undefined, 'an older host')
})

test("a thread's Fast mode and compaction read as the host sends them, and as nothing from an older host", () => {
  const row = (extra: object) => normalizeWork([{ id: 't', title: 'Fix', status: 'working', ...extra }])[0]
  assert.deepEqual([row({ fastMode: true, compaction: 'early' }).fastMode, row({ fastMode: true, compaction: 'early' }).compaction], [true, 'early'])
  assert.equal(row({ compaction: 120000 }).compaction, 120000, 'a size in tokens')
  assert.equal(row({ compaction: 'soon' }).compaction, undefined, 'one this app does not know')
  assert.deepEqual([row({}).fastMode, row({}).compaction], [undefined, undefined], 'an older host')
})
