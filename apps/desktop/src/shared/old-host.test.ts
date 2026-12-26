// Hosts before 2.66.0: goes when MIN_HOST reaches 2.66.0.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { buildChat } from '../renderer/views/chat/chat-items.ts'
import { linkOf } from '../renderer/views/chat/conversation-state.ts'
import type { ConversationLink, Entry, EntryData } from './models.ts'
import { conclusionsOn } from './old-host.ts'

const entry = (id: string, kind: Entry['kind'], data: unknown): Entry =>
  ({ id, seq: 1, botId: 'a', rev: 1, kind, turn: 1, data: data as EntryData, createdAt: 0, updatedAt: 0 })

/** A capsule as a 2.65.0 host sends it. */
const sent = (id: string, status: string, more: object = {}) =>
  entry(id, 'notice', { text: 'Messaged Owen', style: 'info', conversation: { id: 'c', name: 'Owen', status, incoming: false, ...more } })

test('on a 2.65.0 host a talk that still waits stays in the chat, and only those that are over fold', () => {
  const rows = buildChat([sent('1', 'completed'), sent('2', 'cancelled'), sent('3', 'sent'), sent('4', 'queued'), sent('5', 'completed')])
    .filter((item) => item.kind !== 'separator')
  assert.deepEqual(rows.map((item) => [item.kind, 'entries' in item ? item.entries.length : 1]),
    [['talks', 2], ['conversation', 1], ['conversation', 1], ['talks', 1]])
})

test('work a 2.65.0 host handed out stays in the chat as work, whatever came of it', () => {
  const rows = buildChat(['sent', 'completed', 'failed'].map((status) => sent(status, status, { lead: 'handedOut' })))
  assert.deepEqual(rows.filter((item) => item.kind !== 'separator').map((item) => item.kind), ['conversation', 'conversation', 'conversation'])
})

test('a page of a 2.65.0 host, whose messages name whom they ask by id, still shows', () => {
  const asks = entry('1', 'agent', { text: 'Which one?', final: true, author: 'a', request: { id: 'r', from: 'a', to: 'b', status: 'sent' } })
  const says = entry('2', 'agent', { text: 'And this.', final: true, author: 'a' })
  const rows = buildChat([asks, says]).filter((item) => item.kind === 'entry')
  assert.deepEqual(rows.map((item) => item.kind === 'entry' && item.groupStart), [true, true])
})

test('what an exchange came to on a 2.65.0 host shows under the message it ended with, once and to whom it went', () => {
  const report = { home: 'a', from: 'Owen', topic: 'Backups', level: 'ask', through: 4 }
  const said = conclusionsOn({ text: 'Agreed.', reports: [
    { ...report, to: 'Mira', delivery: 'home', text: 'Keep four weeks.', foldable: true },
    { ...report, to: 'Owen', delivery: 'history', text: 'Ask again in May.' },
    { ...report, to: null, level: null, text: 'Nobody pays.' },
    { ...report, to: 'Mira', text: ' Agreed. ' },
  ] } as unknown as EntryData)
  assert.deepEqual(said.map(({ to, level, text, foldable }) => [to, level, text, foldable]),
    [['Mira', 'ask', 'Keep four weeks.', true], [null, 'ask', 'Ask again in May.', undefined], [null, 'allow', 'Nobody pays.', undefined]])
  assert.deepEqual(conclusionsOn({ text: 'Fine.' }), [])
})

test('what a 2.65.0 host told a thread stays on its page as what it was told, not as a talk that is over', () => {
  const told = (id: string, more: object = {}, status = 'completed', conversationAnchor: string | undefined = undefined) =>
    entry(id, 'user', { text: 'Fix the login.', from: 'host', conversation: { id: 'c', name: 'Ada', status, incoming: true, ...more }, conversationAnchor })
  const rows = buildChat([told('1'), told('2', { app: { label: 'Cursor' } })]).filter((item) => item.kind !== 'separator')
  assert.deepEqual(rows.map((item) => item.kind), ['conversation', 'conversation'])
  // A thread's words come with no anchor, a chat's history of them with the exchange they were.
  for (const at of [undefined, 'exchange:c:followup:1']) assert.deepEqual(linkOf(told('1', {}, 'completed', at)), { id: 'c', name: 'Ada', brought: true }, 'nobody answers it')
  const answered = (status: string) => linkOf(told('3', {}, status, 'm1'))
  assert.deepEqual(['completed', 'failed', 'cancelled'].map((status) => answered(status)?.state), ['answered', 'failed', 'stopped'], 'an answer says how it ended')
})

test('what came home from a 2.65.0 host names whose it is, how it ended and what it is held to', () => {
  const conclusion = { conversation: 'c', from: 'Owen', to: 'Ada', topic: 'Backups', text: 'Keep four weeks.', level: 'ask', failed: false }
  const link = { id: 'c', name: 'Owen', topic: 'Backups', level: 'ask', state: 'answered', brought: true, words: 'Keep four weeks.' }
  const inChat = entry('1', 'notice', { text: 'Settled with Owen: Keep…', style: 'info', conclusion })
  const inThread = entry('2', 'user', { text: 'Settled with Owen: Keep…', from: 'host', relay: true, concluded: true, conclusion })
  assert.deepEqual([linkOf(inChat), linkOf(inThread)], [link, link])
  assert.deepEqual(buildChat([inChat, inThread]).map((item) => item.kind), ['separator', 'conversation', 'conversation'])
  const failed = linkOf(entry('3', 'notice', { text: '', conclusion: { ...conclusion, conversation: '', to: null, failed: true } }))
  assert.deepEqual([failed?.id, failed?.state], [null, 'failed'], 'one with no page has its words')
  assert.equal(linkOf(entry('4', 'notice', { text: '', conclusion: { home: 'a', to: 'Ada', text: 'Fine.', level: 'allow' } })), null, 'the card of a page of today')
})

test("a capsule of today is left as it is", () => {
  const now: ConversationLink = { id: 'c', name: 'Owen', state: 'done', work: true }
  const [, row] = buildChat([entry('1', 'notice', { text: '', conversation: now })])
  assert.equal(row?.kind, 'conversation')
})
