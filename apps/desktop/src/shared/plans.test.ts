import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isNoPlanYet, normalizePlanText, planLinks, planUnavailableOf } from './plans.ts'
import { normalizeBot } from './models.ts'
import { groupParts, normalizeWork, taskLine, threadSections, workSections, type ThreadGrouping, type WorkStatus, type WorkTask } from './work.ts'

const same = (text: string) => text
const row = (id: string, change: Record<string, unknown> = {}) => normalizeWork([{ id, title: `Title ${id}`, status: 'working', origin: 'user', ...change }])[0]!

test('a plan row reads its kind, latest plan, links and start card; a part that does not read is left out', () => {
  const plan = row('p', { kind: 'plan', planDoc: { version: 3, title: 'Auth', savedAt: 9 }, started: ['w1', 7, 'w2'], sandboxReason: 'none', startCard: true })
  assert.deepEqual([plan.kind, plan.planDoc, plan.started, plan.startCard], ['plan', { version: 3, title: 'Auth', savedAt: 9 }, ['w1', 'w2'], true])
  assert.equal('sandboxReason' in plan, false)
  const working = row('w1', { fromPlan: { task: 'p', version: 2 } })
  assert.deepEqual([working.kind, working.fromPlan], [undefined, { task: 'p', version: 2 }])
  // An older host's row, and a kind or hold this app doesn't know, read as ordinary work.
  const odd = row('o', { kind: 'routine', hold: 'vault', planDoc: { title: 'no version' }, sandboxReason: 7, started: 'w1', fromPlan: { task: 'p' }, startCard: 'yes' })
  for (const key of ['kind', 'hold', 'planDoc', 'started', 'fromPlan', 'startCard', 'sandboxReason']) assert.equal(key in odd, false, key)
  assert.equal('kind' in row('plain'), false)
})

test('a plan says the OS sandbox holds it only where its host does', () => {
  assert.equal(row('p', { kind: 'plan', hold: 'sandbox' }).hold, 'sandbox')
  // Hosts before 2.64.0 also held plans by the agent's mode, Codync's checks or a copy, or named no hold.
  for (const hold of ['mode', 'gate', 'copy', 'vault', '', 7, true, null, undefined]) assert.equal('hold' in row('p', { kind: 'plan', hold }), false, String(hold))
  assert.equal('hold' in row('p', { kind: 'plan' }), false)
})

test("a plan's links name its working threads, a working thread's its plan; one no longer in the list is left out", () => {
  const work = [row('p', { kind: 'plan', started: ['w1', 'gone'] }), row('w1', { title: 'Build it', fromPlan: { task: 'p', version: 2 } })]
  assert.deepEqual(planLinks(work[0]!, work, same), [{ taskId: 'w1', text: 'Working · Build it' }])
  assert.deepEqual(planLinks(work[1]!, work, same), [{ taskId: 'p', text: 'From plan · Title p · v2' }])
  assert.deepEqual(planLinks(work[1]!, [work[1]!], same), [])
  assert.deepEqual(planLinks(row('x'), work, same), [])
})

test('readPlan reads its version and versions; before the first save it is an empty state', () => {
  const read = normalizePlanText({ version: 2, title: 'Two', text: '# Two', savedAt: 5, versions: [{ version: 2, title: 'Two', savedAt: 5 }, { version: 1, title: 'One', savedAt: 1 }, { title: 'bad' }] })
  assert.deepEqual([read.version, read.text, read.versions.map((v) => v.version)], [2, '# Two', [2, 1]])
  assert.deepEqual(normalizePlanText({ version: 1, title: 'One', text: 'x' }).versions.map((v) => v.version), [1], 'at least the one shown')
  assert.equal(isNoPlanYet('no plan saved yet'), true)
  assert.equal(isNoPlanYet('Error: No plan saved yet'), true)
  assert.equal(isNoPlanYet('connection lost'), false)
})

test('the Threads page lists a plan where its group puts it, before the group\'s other threads; one whose start card waits under Needs you', () => {
  const at = (id: string, status: WorkStatus, createdAt: number, change: Record<string, unknown> = {}): WorkTask => row(id, { status, createdAt, folder: '/w/other', ...change })
  const roster = [{ ref: 'code', bot: { name: 'Code', cwd: '/w/code', work: [
    at('t', 'working', 1),
    at('p1', 'working', 2, { kind: 'plan' }),
    at('p2', 'done', 4, { kind: 'plan' }),
    at('p3', 'needsYou', 3, { kind: 'plan', startCard: true }),
  ] } }]
  for (const grouping of ['folder', 'bot', 'computer'] satisfies ThreadGrouping[]) {
    const all = threadSections(roster, grouping, (of) => of.ref)
    assert.deepEqual(all.needsYou.map((r) => r.task.id), ['p3'], `${grouping}: a plan whose start card waits is under Needs you`)
    assert.equal(all.groups.length, 1, `${grouping}: one group, plans in it`)
    const parts = groupParts(all.groups[0]!.rows)
    assert.deepEqual([parts.threads.map((r) => r.task.id), parts.plans.map((r) => r.task.id)], [['t'], ['p2', 'p1']], `${grouping}: plans newest first, apart from the threads`)
    assert.deepEqual(all.groups[0]!.rows.map((r) => r.task.id), ['p2', 'p1', 't'], `${grouping}: plans first, in the order shown`)
  }
  assert.deepEqual(threadSections(roster, 'none', (of) => of.ref).recent.map((r) => r.task.id), ['p2', 'p1', 't'], 'ungrouped: in their normal place')
  assert.deepEqual(threadSections(roster, 'status', (of) => of.ref).byStatus.flatMap((g) => g.rows).map((r) => r.task.id).sort(), ['p1', 'p2', 't'], 'by status: in their status groups')
})

test("a bot's Details lists a working plan after its seated threads, outside the limit: it takes no seat", () => {
  const work = normalizeWork([
    { id: 't', title: 't', status: 'working', thread: 'thread-t', seat: true },
    { id: 'p', title: 'p', status: 'working', thread: 'thread-p', kind: 'plan', seat: false },
  ])
  const sections = workSections(work, 2)
  assert.deepEqual(sections.threads.map((t) => t.id), ['t'])
  assert.deepEqual(sections.outside.map((t) => t.id), ['p'])
  assert.equal(sections.inUse, 1)
})

test('a plan not started yet stays open: in Threads on the Details, never in Recent or Done', () => {
  const work = normalizeWork([
    { id: 'o', title: 'o', status: 'done', thread: 'thread-o', kind: 'plan', seat: false, planOpen: true, origin: 'user' },
    { id: 'r', title: 'r', status: 'done', thread: 'thread-r', kind: 'plan', seat: false, started: ['w'], origin: 'user' },
  ])
  const sections = workSections(work, 2)
  assert.deepEqual([sections.outside.map((t) => t.id), sections.recent.map((t) => t.id)], [['o'], ['r']], 'one work started from is a record')
  assert.equal(sections.inUse, 0, 'it takes no seat')
  assert.equal(taskLine(work[0]!, same), 'Planning')
  assert.equal(taskLine(work[1]!, same), 'Done')
  const roster = [{ ref: 'code', bot: { name: 'Code', cwd: '/w/code', work } }]
  const groups = threadSections(roster, 'status', (of) => of.ref).byStatus
  assert.deepEqual(groups.map((g) => [g.group, g.rows.map((r) => r.task.id)]), [['waiting', ['o']], ['rest', ['r']]], 'by status: an open plan is never done')
})

test("a bot without plan mode here says why; one with it, or from an older host, has none", () => {
  const text = "Plan mode isn't available here: this computer can't run the OS sandbox."
  assert.deepEqual(normalizeBot({ id: 'b', planUnavailable: { reason: 'computer', text } }).planUnavailable, { reason: 'computer', text })
  assert.equal(normalizeBot({ id: 'b', planUnavailable: null }).planUnavailable, null)
  assert.equal(normalizeBot({ id: 'b' }).planUnavailable, null, 'an older host')
  assert.deepEqual(planUnavailableOf({ reason: 'vault', text }), { reason: 'other', text }, 'a reason this app does not know')
  assert.equal(planUnavailableOf({ reason: 'computer', text: '' }), null, 'nothing to say')
  assert.equal(planUnavailableOf('yes'), null)
})
