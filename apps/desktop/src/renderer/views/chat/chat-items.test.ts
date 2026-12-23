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

test('requests in a row in one conversation between bots are one line', () => {
  const asked = (conversation: string) => notice('Review it', '', { conversation: { id: conversation } })
  const entries = [asked('dex'), asked('dex'), asked('owen'), asked('dex')]
  assert.deepEqual(buildChat(entries).flatMap((item) => (item.kind === 'conversation' ? [item.entries.length] : [])), [2, 1, 1])
})

test('answered approvals fold only with their neighbours, however they ended; a capsule or a message ends the run', () => {
  const card = (status: string, selected?: string) =>
    ({ ...notice('', ''), kind: 'permission', data: { status, selected, options: [{ optionId: 'a', kind: 'allow_once' }, { optionId: 'r', kind: 'reject_once' }] } }) as unknown as Entry
  const capsule = notice('Review it', '', { conversation: { id: 'dex' } })
  const says = { ...notice('Done', ''), kind: 'agent', data: { text: 'Done', final: true } } as unknown as Entry
  const kinds = (entries: Entry[]) => buildChat(entries).flatMap((item) => (item.kind === 'separator' ? [] : [item.kind === 'requests' ? item.entries.length : item.kind]))
  assert.deepEqual(kinds([card('answered', 'a'), card('answered', 'r'), card('expired')]), [3])
  assert.deepEqual(kinds([card('answered', 'a'), capsule, card('answered', 'a'), card('answered', 'a'), says, card('answered', 'a')]), ['entry', 'conversation', 2, 'entry', 'entry'])
  assert.deepEqual(kinds([card('answered', 'a'), card('pending')]), ['entry', 'entry'], 'one that waits stays a card')
})

test('a chat and a thread of one bot asking in a row each get their own name over them', () => {
  const says = (author: string, taskId?: string) => {
    seq += 1
    return { id: `e${seq}`, seq, kind: 'agent', createdAt: seq, data: { text: 'Is it safe?', final: true, author, ...(taskId ? { fromThread: { taskId, title: 'Fix login', botId: author } } : {}) } } as unknown as Entry
  }
  const named = buildChat([says('a'), says('a'), says('a', 't1'), says('a', 't1'), says('a', 't2'), says('b')]).flatMap((item) => (item.kind === 'entry' ? [item.groupStart] : []))
  assert.deepEqual(named, [true, false, true, false, true, true])
})
