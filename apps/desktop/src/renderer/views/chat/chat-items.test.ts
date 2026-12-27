import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry } from '@shared/models'
import { buildChat, showingRoutineRuns } from './chat-items.ts'

let seq = 0
const notice = (text: string, routineId: string, data: object = {}, after = 0) => {
  seq += 1
  return { id: `e${seq}`, seq, kind: 'notice', createdAt: seq * 1000 + after, data: { text, routineId, ...data } } as unknown as Entry
}
const run = (routineId: string, name: string, after = 0) => notice(`Routine · ${name}`, routineId, { runId: 'r' }, after)
const lines = (entries: Entry[]) =>
  buildChat(entries).map((item) => (item.kind === 'separator' ? '—' : item.kind === 'routineRuns' ? `${item.entry.data.text} (${item.entries.length})` : item.entry.data.text))

test("a routine's runs in a row are one counted line under its latest name", () => {
  const scouts = [...Array.from({ length: 12 }, () => run('a', 'Scout')), run('a', 'Scout triage')]
  assert.deepEqual(lines(scouts), ['—', 'Routine · Scout triage (13)'])
  assert.equal(buildChat(scouts).at(-1)!.id, scouts[0]!.id)
})

test('anything between them starts a new line, and a pause alone does not', () => {
  const entries = [
    run('a', 'A'), run('a', 'A'), run('b', 'B'), run('a', 'A'),
    notice('Routine could not finish: no', 'a', { runId: 'r', retry: false }), run('a', 'A'),
    notice('Updated routine: A', 'a'), run('a', 'A'),
    run('a', 'A', 4_000_000),
  ]
  assert.deepEqual(lines(entries), ['—', 'Routine · A (2)', 'Routine · B', 'Routine · A', 'Routine could not finish: no', 'Routine · A', 'Updated routine: A', '—', 'Routine · A (2)'])
  assert.equal(buildChat(entries).at(-2)!.id, `sep-${entries[7]!.id}`)
})

const checkIn = (i: number, createdAt: number) =>
  ({ id: `c${i}`, seq: i, kind: 'notice', createdAt, data: { text: 'Routine · Check in', routineId: 'c', runId: `r${i}` } }) as unknown as Entry

test("a twice-daily routine's runs, days apart, are one line under the latest run's separator", () => {
  // 5 PM and 2 AM, from Dec 10 5 PM to Dec 16 5 PM.
  const start = Date.UTC(2026, 11, 10, 17)
  const runs = Array.from({ length: 13 }, (_, i) => checkIn(i, start + Math.ceil(i / 2) * 9 * 3_600_000 + Math.floor(i / 2) * 15 * 3_600_000))
  const latest = runs.at(-1)!
  assert.deepEqual(buildChat(runs), [
    { id: 'sep-c0', kind: 'separator', date: latest.createdAt },
    { id: 'c0', kind: 'routineRuns', entry: latest, entries: runs },
  ])
  // A reply right after the latest run is no new section.
  const reply = { id: 'reply', seq: 99, kind: 'agent', createdAt: latest.createdAt + 60_000, data: { text: 'All good', final: true } } as unknown as Entry
  assert.deepEqual(lines([...runs, reply]), ['—', 'Routine · Check in (13)', 'All good'])
})

test('a line that starts within the hour of a message gets its own separator once a later run joins it', () => {
  const said = { id: 'said', seq: 0, kind: 'user', createdAt: 0, data: { text: 'hi' } } as unknown as Entry
  const later = checkIn(1, 9 * 3_600_000)
  assert.deepEqual(lines([said, checkIn(0, 60_000)]), ['—', 'hi', 'Routine · Check in'])
  const items = buildChat([said, checkIn(0, 60_000), later])
  assert.deepEqual(items.map((item) => item.kind), ['separator', 'entry', 'separator', 'routineRuns'])
  assert.deepEqual(items[2], { id: 'sep-c0', kind: 'separator', date: later.createdAt })
})

test("an older host's failure notice, which has no retry key, stays its own line", () => {
  const failed = notice('Routine could not finish: old', 'a', { runId: 'r', style: 'error' })
  assert.deepEqual(lines([run('a', 'A'), failed]), ['—', 'Routine · A', 'Routine could not finish: old'])
})

test('with routine runs hidden, only what the user needs from a routine stays: its reply, a failure to retry, Created routine', () => {
  const reply = { id: 'reply', seq: 99, kind: 'agent', createdAt: 99_000, data: { text: 'Cleaned 3 worktrees', final: true } } as unknown as Entry
  const entries = [
    notice('Created routine: A', 'a'),
    run('a', 'A'),
    notice('Routine could not finish: limit. Trying again in 5 minutes.', 'a', { runId: 'r', retry: false, style: 'info' }),
    notice('Routine could not finish: timed out', 'a', { runId: 'r', retry: true, style: 'error' }),
    reply,
  ]
  assert.deepEqual(lines(showingRoutineRuns(entries, false)), ['—', 'Created routine: A', 'Routine could not finish: timed out', 'Cleaned 3 worktrees'])
  assert.equal(showingRoutineRuns(entries, true), entries)
})

test("with routine runs hidden, a workflow's lines stay: they carry a runId too, but no routine", () => {
  const workflow = (text: string, kind: string) =>
    ({ id: `w${++seq}`, seq, kind: 'notice', createdAt: seq * 1000, data: { text, workflowId: 'w', runId: 'wr', stepId: 's', notice: kind } }) as unknown as Entry
  const entries = [workflow('Workflow · Release', 'workflow'), workflow('Shipped 2.61.1', 'workflow-output')]
  assert.deepEqual(showingRoutineRuns(entries, false), entries)
})

test('every round has a capsule of its own; talks in a row that brought nothing are one line, whatever time is between', () => {
  const talk = (conversation: object, hours = 0) => {
    const entry = notice('', '', { conversation: { id: 'dex', name: 'Dex', ...conversation } })
    return { ...entry, createdAt: entry.createdAt + hours * 3_600_000 } as Entry
  }
  const shape = (entries: Entry[]) => buildChat(entries).filter((item) => item.kind !== 'separator').map((item) => (item.kind === 'talks' ? item.entries.length : item.kind))
  const over = { state: 'answered' }
  assert.deepEqual(shape([talk({ ...over, brought: true }), talk({ ...over, brought: true })]), ['conversation', 'conversation'])
  assert.deepEqual(shape([talk(over), talk({ state: 'failed' }), talk(over, 5), notice('Shipped', ''), talk(over)]), [3, 'entry', 1])
  assert.deepEqual(shape([talk(over), talk({ state: 'waiting' }), talk({ state: 'done', work: true }), talk(over)]), [1, 'conversation', 'conversation', 1])
})

test('answered approvals fold only with their neighbours, however they ended; a capsule or a message ends the run', () => {
  const card = (status: string, selected?: string) =>
    ({ ...notice('', ''), kind: 'permission', data: { status, selected, options: [{ optionId: 'a', kind: 'allow_once' }, { optionId: 'r', kind: 'reject_once' }] } }) as unknown as Entry
  const capsule = notice('Review it', '', { conversation: { id: 'dex', name: 'Dex', state: 'waiting' } })
  const says = { ...notice('Done', ''), kind: 'agent', data: { text: 'Done', final: true } } as unknown as Entry
  const kinds = (entries: Entry[]) => buildChat(entries).flatMap((item) => (item.kind === 'separator' ? [] : [item.kind === 'requests' ? item.entries.length : item.kind]))
  assert.deepEqual(kinds([card('answered', 'a'), card('answered', 'r'), card('expired')]), [3])
  assert.deepEqual(kinds([card('answered', 'a'), capsule, card('answered', 'a'), card('answered', 'a'), says, card('answered', 'a')]), ['entry', 'conversation', 2, 'entry', 'entry'])
  assert.deepEqual(kinds([card('answered', 'a'), card('pending')]), ['entry', 'entry'], 'one that waits stays a card')
  assert.deepEqual(kinds([card('answered', 'a'), notice('', '', { conversation: { id: 'dex', name: 'Dex', state: 'answered' } }), card('answered', 'a')]), ['entry', 'talks', 'entry'], 'folded talks end the run too')
})

test('a chat and a thread of one bot asking in a row each get their own name over them', () => {
  const says = (author: string, taskId?: string) => {
    seq += 1
    return { id: `e${seq}`, seq, kind: 'agent', createdAt: seq, data: { text: 'Is it safe?', final: true, author, ...(taskId ? { fromThread: { taskId, title: 'Fix login', botId: author } } : {}) } } as unknown as Entry
  }
  const named = buildChat([says('a'), says('a'), says('a', 't1'), says('a', 't1'), says('a', 't2'), says('b')]).flatMap((item) => (item.kind === 'entry' ? [item.groupStart] : []))
  assert.deepEqual(named, [true, false, true, false, true, true])
})

test('what led to each of two answers at once is one line under its own', () => {
  const did = (id: string, turn: number, author: string, kind: Entry['kind'], data: Entry['data']) =>
    ({ id, seq: 1, botId: 'g', rev: 1, kind, turn, createdAt: 1, updatedAt: 1, data: { author, ...data } })
  const tool = (id: string, turn: number, author: string) => did(id, turn, author, 'tool', { bookkeeping: false })
  const says = (id: string, turn: number, author: string) => did(id, turn, author, 'agent', { text: id, final: true })
  const entries = [tool('passed', 1, 'b'), tool('a1', 2, 'a'), tool('b1', 3, 'b'), tool('a2', 2, 'a'), says('b says', 3, 'b'), says('a says', 2, 'a'), says('b again', 4, 'b')]
  const rows = (steps: boolean) => buildChat(entries, { steps }).flatMap((item) => (item.kind === 'steps' ? [item.entries.map((e) => e.id).join(' ')] : item.kind === 'entry' ? [item.id] : []))
  assert.deepEqual(rows(true), ['b says', 'b1', 'a says', 'a1 a2', 'b again'])
  assert.deepEqual(rows(false), ['b says', 'a says', 'b again'])
})

test('the steps before a question on the way are with those of the answer', () => {
  const step = (id: string, at: Partial<Entry>, data: Entry['data']) => ({ id, seq: 1, botId: 'g', rev: 1, kind: 'tool' as const, turn: 2, createdAt: 1, updatedAt: 1, ...at, data: { author: 'a', ...data } })
  const entries = [step('before', {}, { bookkeeping: false }), step('asks', { kind: 'agent', turn: 0 }, { text: 'x', final: true, request: { to: [{ id: 'b', name: 'B' }] } }),
    step('after', {}, { bookkeeping: false }), step('answers', { kind: 'agent' }, { text: 'x', final: true })]
  const rows = buildChat(entries, { steps: true }).flatMap((item) => (item.kind === 'steps' ? [item.entries.map((e) => e.id).join(' ')] : item.kind === 'entry' ? [item.id] : []))
  assert.deepEqual(rows, ['asks', 'answers', 'before after'])
})

test('a message that asks others, or was written elsewhere, says so over it', () => {
  const says = (data: Entry['data']) => ({ id: String(Math.random()), seq: 1, botId: 'g', rev: 1, kind: 'agent' as const, turn: 1, createdAt: 1, updatedAt: 1, data: { author: 'a', text: 'x', final: true, ...data } })
  const to = [{ id: 'b', name: 'B' }]
  const heads = buildChat([says({}), says({}), says({ request: { to } }), says({ request: { to } }), says({ fromChat: true })]).flatMap((item) => (item.kind === 'entry' ? [item.groupStart] : []))
  assert.deepEqual(heads, [true, false, true, false, true])
})
