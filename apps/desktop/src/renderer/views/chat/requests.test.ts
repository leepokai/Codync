import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry, EntryData } from '@shared/models'
import { translate } from '../../../shared/l10n.ts'
import {
  decisionChoice, decisionQuestion, grantOptionLabel, isGrantRequest, isNetworkRequest, isSettledRequest, networkTitle, permissionOptionLabel, permissionOutcomeLabel,
  requestDetail, requestEnding, requestIcon, requestLine, requestName, requestParams, requestSays, requestState, runWords, saysMore, sentText,
} from './requests.ts'

test('an MCP tool reads as its name in words and its server', () => {
  assert.deepEqual(requestName('memory-read_memory: read_memory'), { name: 'Read memory', source: 'memory', literal: false })
  assert.deepEqual(requestName('codync-mem-search_history: search_history'), { name: 'Search history', source: 'codync-mem', literal: false })
})

test('anything else stays as the agent wrote it', () => {
  assert.deepEqual(requestName('`date`'), { name: 'date', source: null, literal: true })
  assert.deepEqual(requestName('Edit src/app.ts'), { name: 'Edit src/app.ts', source: null, literal: true })
})

const options = [
  { optionId: 'a', name: 'Yes', kind: 'allow_once' }, { optionId: 'always', name: 'Always allow `npm test`', kind: 'allow_always' },
  { optionId: 'r', name: 'No', kind: 'reject_once' }, { optionId: 'n', name: '', kind: 'reject_always' },
]
const card = (data: Partial<EntryData>) =>
  ({ id: 'p', kind: 'permission', data: { status: 'answered', selected: 'a', command: 'ls', options, ...data } }) as unknown as Entry
const same = (s: string) => s

test('only an approval that no longer waits is settled', () => {
  assert.equal(isSettledRequest(card({ status: 'pending' })), false)
  assert.equal(isSettledRequest(card({})), true)
  assert.equal(isSettledRequest(card({ status: 'expired' })), true)
  assert.equal(isSettledRequest({ kind: 'agent', data: { status: 'sent' } } as unknown as Entry), false)
})

test('a request allowed once and done stands out in nothing; any other end says so', () => {
  const state = (data: Partial<EntryData>) => requestState(card(data).data)
  assert.equal(state({}), null)
  assert.equal(state({ failed: true }), 'failed')
  assert.equal(state({ selected: 'always' }), 'always')
  assert.equal(state({ selected: 'r' }), 'denied')
  assert.equal(state({ selected: 'n' }), 'never')
  assert.equal(state({ status: 'cancelled', selected: undefined }), 'cancelled')
  assert.equal(state({ status: 'expired', selected: undefined }), 'expired')
  assert.equal(state({ status: 'expired', selected: undefined, askedAgain: true }), 'again')
})

test('neighbouring requests count the ones that ran, then how the others ended', () => {
  const words = (...cards: Entry[]) => { const { title, ends } = runWords(cards, same); return [title, ...ends.map((e) => e.text)] }
  assert.deepEqual(words(card({}), card({})), ['Ran 2 commands'])
  assert.deepEqual(words(card({}), card({ failed: true }), card({ selected: 'r' })), ['Ran 2 commands', '1 failed', '1 denied'])
  assert.deepEqual(words(card({}), card({ selected: 'n' })), ['Ran 1 command', '1 denied'])
  assert.deepEqual(words(card({}), card({ command: undefined, toolKind: 'edit' })), ['Used 2 tools'])
  assert.deepEqual(words(card({ status: 'expired' }), card({ status: 'cancelled' })), ['2 tool requests', '1 cancelled', '1 expired'])
})

test('a request reads as what it did: a tool\'s sentence, the agent\'s words, a sentence of Codync\'s, or its command', () => {
  const tr = (s: string) => `«${s}»`
  const line = (data: Partial<EntryData>) => requestLine(card(data).data, tr)
  const tool = { server: 'chat', name: 'add_task', title: 'Add task: Fix login', icon: 'task' as const }
  assert.deepEqual(line({ tool }), { text: '«Add task: Fix login»', source: null, code: false })
  assert.deepEqual(line({ summary: { kind: 'note', text: 'Restart the watch' } }), { text: 'Restart the watch', source: null, code: false })
  assert.deepEqual(line({ summary: { kind: 'phrase', text: 'Edit notes.md' } }), { text: '«Edit notes.md»', source: null, code: false })
  // The real phrases: a sentence with this few words of Codync's own is still translated.
  const inChinese = (text: string) => requestLine(card({ summary: { kind: 'phrase', text } }).data, (s) => translate(s, 'zh')).text
  assert.deepEqual(['Edit notes.md', 'Read docs.example.com', 'Delete notes.md', 'Change 3 files'].map(inChinese),
    ['编辑 notes.md', '读取 docs.example.com', '删除 notes.md', '改了 3 个文件'])
  assert.deepEqual(line({ summary: { kind: 'code', text: 'npm test' } }), { text: 'npm test', source: null, code: true })
  assert.deepEqual(line({ title: '`ls -la`' }), { text: 'ls -la', source: null, code: true })
})

test('under an opened request its ending is plain for one answer, the agent\'s own words for one that reaches further', () => {
  assert.equal(requestEnding(card({}).data, same), 'Allowed')
  assert.equal(requestEnding(card({ selected: 'r' }).data, same), 'Denied')
  assert.equal(requestEnding(card({ selected: 'always' }).data, same), 'Always allow `npm test`')
  assert.equal(requestEnding(card({ status: 'expired' }).data, same), 'Expired')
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

test("a request's own text that is the agent's note shows once", () => {
  const says = (detail: string, kind: 'note' | 'code') => requestSays({ detail, summary: { kind, text: 'Run the tests' } }, same).text
  assert.equal(says('Run the tests', 'note'), null)
  assert.equal(says('It needs the network', 'note'), 'It needs the network')
  assert.equal(says('Run the tests', 'code'), 'Run the tests')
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
  assert.equal(isGrantRequest({ ...card, actionKind: 'groupJoin' }), true)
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
