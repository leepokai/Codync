import { test } from 'node:test'
import assert from 'node:assert/strict'
import { accessRowLine, accessTable, changedRow, isCatchAll, levelChoices, levelLabel, readAccessGroups, ruleApps, withRow } from './access-rules.ts'

const raw = [
  { kind: 'cloud', levels: ['deny', 'read', 'ask', 'auto', 'allow'], rows: [
    { from: 'cloud:*', to: 'b1', access: 'deny', levels: ['deny', 'read', 'ask', 'auto', 'allow'], label: null, toLabel: 'Reviewer' },
    { from: 'cloud:https://chatgpt.com/c.json', to: '*', access: 'root', label: 'chatgpt@cloud' },
    { from: 'cloud:*', to: '*', access: 'auto' },
    { to: 'no from' },
  ] },
  { kind: 'session', levels: ['deny', 'read', 'ask', 'auto', 'allow'], rows: [{ from: 'session:*', to: '*', access: 'auto' }] },
  { kind: 'later', levels: [], rows: [] },
  { nope: true },
  { kind: 'computer', network: 'n', levels: ['deny', 'ask', 'auto', 'allow'], rows: [
    { from: '*@laptop', to: '*', access: 'ask', network: 'n' },
    { from: '*', to: 'api-claude', access: 'allow', network: 'n', levels: ['deny', 'allow'] },
  ] },
]

test('groups read lossily, and a level this app does not know reads as deny', () => {
  const groups = readAccessGroups(raw)
  assert.deepEqual(groups.map((g) => g.kind), ['cloud', 'session', 'later', 'computer'], 'an unreadable group is left out, never the list')
  assert.equal(groups[0]!.rows.length, 3, 'a row without from is left out')
  assert.equal(groups[0]!.rows[1]!.access, 'deny')
  assert.deepEqual(readAccessGroups(undefined), [], 'an older host has none')
})

test('the whole table goes back in order, without what only the apps read', () => {
  const groups = readAccessGroups(raw)
  const table = accessTable(groups)
  assert.equal(table.length, 6)
  assert.deepEqual(table[0], { from: 'cloud:*', to: 'b1', access: 'deny' })
  assert.deepEqual(table[4], { from: '*@laptop', to: '*', access: 'ask', network: 'n' })
  const changed = accessTable(changedRow(groups, 'session', 0, 'ask'))
  assert.equal(changed[3]!.access, 'ask')
  assert.equal(accessTable(changedRow(groups, 'cloud', 0, null)).length, 5, 'deleted')
  const added = withRow(groups, 'session', { from: 'session:api', to: 'b1', access: 'read' })
  assert.deepEqual(added.find((g) => g.kind === 'session')!.rows.map((r) => r.from), ['session:api', 'session:*'])
})

test('a row reads as whom it names, and a mailbox row says Delivered', () => {
  const groups = readAccessGroups(raw)
  const tr = (s: string) => s
  assert.equal(accessRowLine(groups[0]!.rows[0]!, tr), 'Any assistant → Reviewer')
  assert.equal(accessRowLine(groups[0]!.rows[1]!, tr), 'chatgpt@cloud → any bot')
  assert.equal(accessRowLine({ from: 'session:api-claude', to: '*', access: 'auto' }, tr), 'api-claude → any bot')
  assert.ok(isCatchAll(groups[0]!.rows[2]!) && !isCatchAll(groups[0]!.rows[0]!))
  assert.equal(levelLabel('allow', groups[3]!.rows[1]), 'Delivered')
  assert.equal(levelLabel('read'), 'Read only')
})

test('a rule between two apps is offered only where the host names them, and says what each level means there', () => {
  const zed = { id: 'app:zed', label: 'Zed' }
  const cursor = { id: 'app:cursor', label: 'Cursor' }
  const apps = (targets: unknown) => readAccessGroups([{ kind: 'app', levels: ['deny', 'ask'], rows: [
    { from: 'app:zed', to: 'app:cursor', access: 'ask', label: 'Zed', toLabel: 'Cursor', toKind: 'app' },
  ], targets }])
  assert.deepEqual(ruleApps(apps([zed, cursor, { id: 7 }])), [zed, cursor])
  assert.deepEqual(ruleApps(apps([zed])), [], 'one app alone has nobody to name')
  assert.deepEqual(ruleApps(apps(undefined)), [], 'an older host keeps no such rules')
  assert.equal(accessRowLine(apps([])[0]!.rows[0]!, (s) => s), 'Zed → Cursor')
  assert.deepEqual(accessTable(apps([zed, cursor])), [{ from: 'app:zed', to: 'app:cursor', access: 'ask' }])
  assert.deepEqual(levelChoices('app', ['deny', 'ask']).map((l) => l.id), ['deny', 'ask'])
  assert.match(levelChoices('app', ['deny'])[0]!.detail, /answers included/)
  assert.equal(levelChoices('session', ['deny'])[0]!.detail, 'Refused.')
})
