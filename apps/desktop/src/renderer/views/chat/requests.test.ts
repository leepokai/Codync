import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry, EntryData } from '@shared/models'
import { decisionChoice, decisionQuestion, grantOptionLabel, isGrantRequest, isNetworkRequest, networkTitle, permissionOptionLabel, permissionOutcomeLabel, requestDetail, requestIcon, requestName, requestParams, requestSays, saysMore, sentText, settledAs } from './requests.ts'

test('an MCP tool reads as its name in words and its server', () => {
  assert.deepEqual(requestName('memory-read_memory: read_memory'), { name: 'Read memory', source: 'memory', literal: false })
  assert.deepEqual(requestName('codync-mem-search_history: search_history'), { name: 'Search history', source: 'codync-mem', literal: false })
})

test('anything else stays as the agent wrote it', () => {
  assert.deepEqual(requestName('`date`'), { name: 'date', source: null, literal: true })
  assert.deepEqual(requestName('Edit src/app.ts'), { name: 'Edit src/app.ts', source: null, literal: true })
})

test('only a settled approval has an ending, and the answer is part of it', () => {
  const entry = (status: string, selected?: string) =>
    ({ kind: 'permission', data: { status, selected, options: [{ optionId: 'a', kind: 'allow_once' }, { optionId: 'r', kind: 'reject_once' }] } }) as unknown as Entry
  assert.equal(settledAs(entry('pending')), null)
  assert.equal(settledAs(entry('cancelled')), 'cancelled:')
  assert.notEqual(settledAs(entry('answered', 'a')), settledAs(entry('answered', 'r')))
})

test('a card asked again after a restart does not fold with a plainly expired one', () => {
  const expired = (askedAgain?: boolean) => ({ kind: 'permission', data: { status: 'expired', askedAgain } }) as unknown as Entry
  assert.notEqual(settledAs(expired(true)), settledAs(expired()))
  assert.equal(settledAs(expired(true)), settledAs(expired(true)))
})

test('a request that says more than its title on the island opens its chat', () => {
  assert.equal(saysMore({ title: 'ls', command: 'ls' }), false)
  assert.equal(saysMore({ title: '`ls`', command: 'ls' }), false)
  assert.equal(saysMore({ title: 'ls\nrm notes.txt', command: 'ls\nrm notes.txt' }), true)
  assert.equal(saysMore({ title: 'Tidy up', command: 'rm notes.txt' }), true)
  assert.equal(saysMore({ title: 'Edit a.txt', diffs: [{ path: 'a.txt', added: 1, removed: 0, isNew: false, startLine: 1, patch: '+x' }] }), true)
  assert.equal(saysMore({ title: 'Create issue', input: { title: 'Fix' } }), true)
  assert.equal(saysMore({ title: 'Do it', detail: 'It needs the network' }), true)
})

test('a request of no kind takes its symbol from its verb', () => {
  assert.equal(requestIcon('execute', '`date`'), 'terminal')
  assert.equal(requestIcon('other', 'memory-search_history: search_history'), 'magnifyingglass')
  assert.equal(requestIcon(undefined, 'connectors-list_connectors: list_connectors'), 'list.bullet')
  assert.equal(requestIcon(undefined, 'anything'), 'terminal')
})

test('a request shows its detail without the fence, and nothing for no arguments', () => {
  assert.equal(requestDetail('```json\n{}\n```'), null)
  assert.equal(requestDetail('```json\n{"id": 3}\n```'), '{"id": 3}')
  assert.equal(requestDetail('Not in allowlist: date'), 'Not in allowlist: date')
  assert.equal(requestDetail(undefined), null)
})

test("a request's JSON object reads as name and value rows; anything else stays a block", () => {
  assert.deepEqual(requestParams('{"limit": 20, "query": "foo", "shared": true, "tags": ["a"]}'), [['limit', '20'], ['query', 'foo'], ['shared', 'true'], ['tags', '["a"]']])
  assert.equal(requestParams('{}'), null)
  assert.equal(requestParams('[1, 2]'), null)
  assert.equal(requestParams('ls -la'), null)
  assert.equal(requestParams('{not json'), null)
  assert.equal(requestParams(null), null)
})

test('an approval option reads as the agent named it; a blank name falls back to its kind', () => {
  const tr = (s: string) => `«${s}»`
  const options = [
    { optionId: 'once', name: 'Yes', kind: 'allow_once' },
    { optionId: 'session', name: ' Always allow `create_issue` ', kind: 'allow_always' },
    { optionId: 'forever', name: 'Always allow for all sessions', kind: 'allow_always' },
    { optionId: 'deny', name: 'No', kind: 'reject_once' },
    { optionId: 'never', name: '   ', kind: 'reject_always' },
  ]
  assert.deepEqual(options.map((o) => permissionOptionLabel(o, tr)), ['Yes', 'Always allow `create_issue`', 'Always allow for all sessions', 'No', '«Never»'])
  assert.equal(permissionOutcomeLabel('answered', 'session', options, tr), 'Always allow `create_issue`')
  assert.equal(permissionOutcomeLabel('answered', 'once', options, tr), 'Yes')
  assert.equal(permissionOutcomeLabel('answered', 'never', options, tr), '«Never allowed»')
  assert.equal(permissionOutcomeLabel('answered', 'gone', options, tr), '«Answered»')
  assert.equal(permissionOutcomeLabel('cancelled', undefined, options, tr), '«Cancelled»')
  assert.equal(permissionOutcomeLabel('expired', undefined, options, tr), '«Expired»')
  assert.equal(permissionOutcomeLabel('expired', undefined, options, tr, true), '«Asked again below»', 'asked again after a restart')

  const missing = [{ optionId: 'a1', name: null, kind: 'allow_once' }] as unknown as typeof options
  assert.equal(permissionOptionLabel(missing[0], tr), '«Allow once»')
  assert.equal(permissionOutcomeLabel('answered', 'a1', missing, tr), '«Allowed once»')
})

test('settled approvals fold together only when they ended in the same named option', () => {
  const options = [
    { optionId: 'session', name: 'Always allow `create_issue`', kind: 'allow_always' },
    { optionId: 'forever', name: 'Always allow for all sessions', kind: 'allow_always' },
  ]
  const entry = (selected: string, status = 'answered') => ({ kind: 'permission', data: { status, selected, options } }) as unknown as Entry
  assert.equal(settledAs(entry('session')), settledAs(entry('session')))
  assert.notEqual(settledAs(entry('session')), settledAs(entry('forever')))
  assert.equal(settledAs(entry('session', 'pending')), null)
})

test("a card shows what the request's own text says beside its arguments, each thing once", () => {
  const says = (d: EntryData) => requestSays(d, (words) => words)
  const more = '{"mode": "replace", "files": ["a.txt"]}'
  const both = { params: [['mode', 'replace'], ['files', '["a.txt"]']], text: null }
  assert.deepEqual(says({ arguments: { mode: 'replace' }, detail: more }), both, 'a labeled call')
  assert.deepEqual(says({ arguments: {}, detail: more }), both, 'an unlabeled one, whose text says it all')
  assert.deepEqual(says({ arguments: { timeout: 5 }, detail: '```json\n{"files": ["a.txt"]}\n```' }), { params: [['timeout', '5'], ['files', '["a.txt"]']], text: null })
  assert.deepEqual(says({ arguments: { mode: 'replace' }, detail: '{"mode": "append"}' }).params, [['mode', 'replace'], ['mode', 'append']])
  assert.deepEqual(says({ arguments: { mode: 'replace' }, detail: 'Needs the network' }), { params: [['mode', 'replace']], text: 'Needs the network' })
  assert.deepEqual(says({ arguments: {}, detail: '' }), { params: null, text: null })
})

test("a card of Codync's own reads in the app's language, a bot's or an agent's as it wrote it", () => {
  const tr = (words: string) => `<${words}>`
  const plan: EntryData = { question: 'Open a plan thread for “Login”?\n\nIt fails on Safari.', choices: ['Open plan thread'], ours: true }
  assert.equal(decisionQuestion(plan, tr), '<Open a plan thread for “Login”?>\n\nIt fails on Safari.', "what follows the blank line is the bot's")
  assert.equal(decisionChoice(plan, 'Open plan thread', tr), '<Open plan thread>')
  const bots: EntryData = { ...plan, ours: undefined }
  assert.equal(decisionQuestion(bots, tr), plan.question)
  assert.equal(decisionChoice(bots, 'Open plan thread', tr), 'Open plan thread')
  assert.equal(sentText({ text: 'Connected GitHub.', ours: true }, tr), '<Connected GitHub.>')
  assert.equal(sentText({ text: 'Connected GitHub.' }, tr), 'Connected GitHub.', 'what someone wrote stays')
  assert.equal(requestSays({ detail: 'Folder: ~/shop', actionKind: 'devServer' }, tr).text, '<Folder: ~/shop>')
  assert.equal(requestSays({ detail: 'Folder: ~/shop' }, tr).text, 'Folder: ~/shop', "an agent's request")
})

test("a grant request's card (Codync's approval_card for a remoteGrant action) answers Allow or Decline", () => {
  // host/src/agent/bot/updates.rs `approval_card`: options without names, so each client labels them.
  const card = {
    title: 'lead on laptop asks to use this computer: Files, Shell', toolKind: 'other', detail: 'Files: reads and changes files in /srv/app.',
    options: [{ optionId: 'allow', name: '', kind: 'allow_once' }, { optionId: 'deny', name: '', kind: 'reject_once' }],
    status: 'pending', actionKind: 'remoteGrant',
  }
  assert.equal(isGrantRequest(card), true)
  assert.equal(isGrantRequest({ ...card, actionKind: 'devServer' }), false)
  assert.equal(isGrantRequest({}), false)
  assert.deepEqual(card.options.map((o) => grantOptionLabel(o, (s) => s)), ['Allow', 'Decline'])
})

test("a network card reads in the app's words, whatever name the host sends for apps that don't know it", () => {
  const tr = (s: string) => s
  const conversation = { optionId: 'conversation', name: 'As named', kind: 'allow_conversation' }
  assert.equal(permissionOptionLabel(conversation, tr), 'Allow for this conversation')
  assert.equal(permissionOutcomeLabel('answered', 'conversation', [conversation], tr), 'Allowed for this conversation')
  assert.equal(networkTitle({ network: { host: 'registry.npmjs.org', bot: 'Shop' } }, tr), 'Connect to registry.npmjs.org')
  assert.equal(isNetworkRequest({}), false)
})
