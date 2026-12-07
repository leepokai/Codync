import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  EMPTY_SIDE_ASK,
  latestConclusion,
  sideActionsShown,
  sideAskBody,
  sideAskReducer,
  sideContext,
  sideErrorDetail,
  sideErrorKind,
  sideHistory,
  sideQuoteLine,
  sideQuoteOf,
  sideQuoteParam,
  type SideAskState,
} from './side-ask.ts'
import type { Entry } from './models.ts'

function entry(id: string, kind: string, text: string, data: Entry['data'] = {}): Entry {
  return { id, seq: Number(id), botId: 'b1', rev: 1, kind, turn: 1, data: { text, ...data }, createdAt: Number(id), updatedAt: Number(id) }
}

const run = (state: SideAskState, ...actions: Parameters<typeof sideAskReducer>[1][]): SideAskState =>
  actions.reduce((current, action) => sideAskReducer(current, action), state)

test('a side question sees the deliberate conversation, not steps, notices, calls or asides', () => {
  const entries = [
    entry('1', 'user', 'start the release'),
    entry('2', 'tool', 'cargo test'),
    entry('3', 'notice', 'a previous side answer', { side: true }),
    entry('4', 'agent', 'the build is green'),
    entry('5', 'agent', 'said in a call', { call: 'call-1' }),
    entry('6', 'agent', 'a side answer kept apart', { side: true }),
    entry('7', 'user', 'and then?'),
  ]
  assert.deepEqual(sideContext(entries, 'Tester'), [
    { who: 'User', text: 'start the release' },
    { who: 'Tester', text: 'the build is green' },
    { who: 'User', text: 'and then?' },
  ])
  assert.deepEqual(sideContext(entries, 'Tester', 2).map((line) => line.text), ['the build is green', 'and then?'], 'the newest lines')
  assert.deepEqual(sideContext([entry('1', 'user', 'x'.repeat(20))], 'Tester', 24, 8)[0]?.text, 'x'.repeat(8))
})

test('a follow-up carries this side conversation and the main chat snapshot, while the chat entries stay untouched', () => {
  const entries = [entry('1', 'user', 'first request'), entry('2', 'agent', 'first answer')]
  const before = entries.map((item) => ({ ...item, data: { ...item.data } }))
  const state = run(
    EMPTY_SIDE_ASK,
    { type: 'draft', draft: 'what changed?' },
    { type: 'ask', id: 'a', question: 'what changed?' },
    { type: 'answer', id: 'a', answer: 'the build is green' },
    { type: 'draft', draft: 'and the tests?' },
    { type: 'ask', id: 'b', question: 'and the tests?' },
    { type: 'answer', id: 'b', answer: 'they pass' },
  )
  assert.deepEqual(sideHistory(state.turns), [
    { question: 'what changed?', answer: 'the build is green' },
    { question: 'and the tests?', answer: 'they pass' },
  ])
  assert.equal(latestConclusion(state.turns), 'they pass')
  const body = sideAskBody('b1', 'ship it?', sideContext(entries, 'Tester'), state.turns)
  assert.equal(body.question, 'ship it?')
  assert.deepEqual(body.context, [
    { who: 'User', text: 'first request' },
    { who: 'Tester', text: 'first answer' },
  ])
  assert.deepEqual(body.history, sideHistory(state.turns))
  assert.deepEqual(entries, before, 'asking beside the chat leaves the main conversation exactly as it was')
})

test('clear resets the side conversation', () => {
  const state = run(
    EMPTY_SIDE_ASK,
    { type: 'draft', draft: 'why?' },
    { type: 'ask', id: 'a', question: 'why?' },
    { type: 'answer', id: 'a', answer: 'because' },
    { type: 'clear' },
  )
  assert.deepEqual(state, EMPTY_SIDE_ASK)
  assert.equal(latestConclusion(state.turns), null)
})

test('a failed side question says whether the host or the agent is the reason', () => {
  assert.equal(sideErrorKind({ status: 404 }), 'unsupported-host')
  assert.equal(sideErrorKind(new Error("this agent can't run without tools")), 'unsupported-agent')
  assert.equal(sideErrorKind(new Error('offline')), 'failed')
  assert.deepEqual(sideErrorDetail(new Error('Side fallback timed out after 30s')), { failure: 'timeout' })
  assert.deepEqual(sideErrorDetail(new Error('Side fallback returned HTTP 499')), { failure: 'timeout' })
  assert.deepEqual(sideErrorDetail(new Error('Side fallback endpoint unreachable')), { failure: 'unreachable' })
  assert.deepEqual(sideErrorDetail(new Error('Side fallback returned HTTP 429 (rate_limit_exceeded)')), {
    failure: 'http-error',
    detail: 'HTTP 429 (rate_limit_exceeded)',
  })
  assert.deepEqual(sideErrorDetail(new Error('Side fallback returned HTTP 400')), {
    failure: 'http-error',
    detail: 'HTTP 400',
  })
  const errState = run(
    EMPTY_SIDE_ASK,
    { type: 'ask', id: 'e', question: 'why?' },
    { type: 'error', id: 'e', failure: 'http-error', detail: 'HTTP 429 (rate_limit_exceeded)' },
  )
  assert.deepEqual(errState.turns[0], {
    id: 'e', question: 'why?', status: 'error', answer: null, error: 'http-error', detail: 'HTTP 429 (rate_limit_exceeded)',
  })
})

test('three follow-ups keep all answers and the newest conclusion, as a multi-turn conversation does', () => {
  const state = run(
    EMPTY_SIDE_ASK,
    { type: 'draft', draft: 'first' },
    { type: 'ask', id: '1', question: 'first' },
    { type: 'answer', id: '1', answer: 'one' },
    { type: 'draft', draft: 'second' },
    { type: 'ask', id: '2', question: 'second' },
    { type: 'answer', id: '2', answer: 'two' },
    { type: 'draft', draft: 'third' },
    { type: 'ask', id: '3', question: 'third' },
    { type: 'answer', id: '3', answer: 'three' },
  )
  assert.deepEqual(state.turns.filter((turn) => turn.status === 'done').map((turn) => (turn.status === 'done' ? turn.answer : '')), ['one', 'two', 'three'])
  assert.equal(state.asking, false)
  assert.equal(latestConclusion(state.turns), 'three')
})

test('a quoted message joins the question as its own context line', () => {
  assert.deepEqual(sideQuoteLine({ author: 'user', text: '  why is\nthis slow?  ' }), { who: 'User', text: 'why is this slow?' })
  assert.deepEqual(sideQuoteLine({ author: 'Chief', text: 'the build failed' }), { who: 'Chief', text: 'the build failed' })
  assert.deepEqual(sideQuoteLine({ author: '', text: 'anon' }), { who: 'User', text: 'anon' })
  assert.equal(sideQuoteLine({ author: 'Chief', text: 'x'.repeat(3_000) }).text.length, 2_400)
})

test('sideQuoteOf and sideQuoteParam keep long multi-line error quotes intact for sideAskBody', () => {
  const longError = `Xingchi: loop detected\n${'trace '.repeat(120)}\nEND_OF_TRACE`
  const quoted = sideQuoteOf(entry('9', 'agent', longError, { author: 'b1', final: true }))
  assert.ok(quoted.text.length > 500 && quoted.text.includes('END_OF_TRACE'))
  const param = sideQuoteParam(quoted, 'Xingchi')
  assert.deepEqual(param, { id: '9', author: 'Xingchi', text: longError.trim() })
  assert.deepEqual(sideQuoteParam({ id: 'u1', author: 'user', text: '  ' }), null)
  const body = sideAskBody('b1', 'what failed?', [], [], param)
  assert.deepEqual(body.quote, { id: '9', author: 'Xingchi', text: longError.trim() })
})

test('the side conversation acts only once it has answered something', () => {
  assert.equal(sideActionsShown(0), false)
  assert.equal(sideActionsShown(1), true)
})
