import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bot, ConversationLink, Entry } from '../../../shared/models.ts'
import { capsuleState, foldsAway, linkOf, markOf, pairName, sidesOf, tabName, twoBots } from './conversation-state.ts'

const link = (more: Partial<ConversationLink> = {}): ConversationLink => ({ id: 'c', name: 'Dex', ...more })

test('a capsule says how its round stands in one word, waiting for the user where a card there does', () => {
  const words = (state: ConversationLink['state'], waiting = 0) => capsuleState(link({ state }), { waiting }).words
  assert.deepEqual((['waiting', 'answered', 'passed', 'failed', 'done', 'stopped'] as const).map((state) => words(state)),
    ['Waiting', 'Answered', 'Nothing to add', 'Failed', 'Done', 'Stopped'])
  assert.equal(words('waiting', 1), 'Waiting for you')
  assert.equal(words('answered', 1), 'Answered', 'over: the card is of a later round')
  assert.equal(capsuleState(link({ state: 'failed' }), undefined).failed, true)
  assert.equal(capsuleState(link({ state: 'stopped' }), undefined).failed, false)
  assert.equal(capsuleState(link(), undefined).words, null)
})

test('only a talk that is over and brought nothing folds away', () => {
  assert.equal(foldsAway(link({ state: 'answered' })), true)
  assert.equal(foldsAway(link({ state: 'answered', brought: true })), false)
  assert.equal(foldsAway(link({ state: 'waiting' })), false)
  assert.equal(foldsAway(link({ state: 'done', work: true })), false)
})

test("a notice and words the host put in a thread are capsules, the user's own words never", () => {
  const entry = (kind: Entry['kind'], data: Entry['data']): Entry => ({ id: 'n', seq: 1, botId: 'a', rev: 1, kind, turn: 1, data, createdAt: 0, updatedAt: 0 })
  assert.equal(linkOf(entry('notice', { conversation: link() }))?.name, 'Dex')
  assert.equal(linkOf(entry('user', { from: 'host', conversation: link() }))?.name, 'Dex')
  assert.equal(linkOf(entry('user', { conversation: link() })), null)
  assert.equal(linkOf(entry('notice', { text: 'Shipped' })), null)
})

test("the other side shows its bot's mark, a thread of the reader's own bot a thread's", () => {
  const bots = new Map(['a', 'b'].map((id) => [id, { id, name: id.toUpperCase() } as Bot]))
  const mark = (more: Partial<ConversationLink>) => {
    const found = markOf(link(more), 'a', bots)
    return found === 'thread' || !found ? found : found.id
  }
  assert.equal(mark({ bot: 'b' }), 'b')
  assert.equal(mark({ bot: 'a', name: 'A' }), 'a', 'in a thread: its bot')
  assert.equal(mark({ bot: 'a', name: 'Fix login' }), 'thread')
  assert.equal(mark({ bot: 'b', work: true }), 'thread')
  assert.equal(mark({}), null, 'on another computer')
})

const bots = new Map(['a', 'b'].map((id) => [id, { id, name: id.toUpperCase() } as Bot]))
const thread = (id: string, title: string, botId = 'a') => ({ id, taskId: `task-${id}`, title, botId })
const between = (members: string[], conversation: Partial<NonNullable<Bot['conversation']>>) =>
  ({ name: 'An old name', members, conversation: { peer: null, level: null, threads: [], ...conversation } })
const marks = (talk: Parameters<typeof sidesOf>[0]) => sidesOf(talk, bots)?.map((side) => [side.name, side.bot?.id])

test('both sides are named as the other may see them, each under its bot', () => {
  const threads = [thread('t1', 'Fix login'), thread('t2', 'Secret roadmap')]
  const siblings = between(['t1', 't2'], { threads, counterparts: { t1: 'Linear thread t2', t2: 'Fix login' } })
  assert.deepEqual(marks(siblings), [['Fix login', 'a'], ['Linear thread t2', 'a']])
  assert.equal(pairName(siblings, bots), 'Fix login ⇄ Linear thread t2')
  assert.equal(twoBots(siblings), false)
  assert.equal(twoBots(between(['a', 't1'], { threads })), false, 'a bot and its own thread')
  assert.equal(twoBots(between(['a', 'b'], {})), true)
  const remote = between(['a'], { peer: { id: 'x@laptop', name: 'X on laptop' } })
  assert.deepEqual(marks(remote), [['A', 'a'], ['X on laptop', undefined]])
  assert.equal(pairName(between(['a', 'b'], {}), bots), 'An old name', 'an older host names only the pair')
})

test("a conversation's tab says what it is about, else the side the panel isn't beside", () => {
  const threads = [thread('t1', 'Fix login'), thread('t2', 'Docs')]
  const counterparts = { t1: 'Docs', t2: 'Fix login' }
  const tab = (topic: string | null, ...beside: string[]) => tabName(between(['t1', 't2'], { threads, counterparts, topic }), bots, beside)
  assert.equal(tab('Release 1.4', 't1', 'a'), 'Release 1.4')
  assert.equal(tab(null, 't1', 'a'), '⇄ Docs')
  assert.equal(tab(null, 't2', 'a'), '⇄ Fix login')
  assert.equal(tab(null, 'a'), '⇄ Docs', 'neither side: the second')
  assert.equal(tab('Docs', 't1', 'a'), '⇄ Docs', "a thread's own title is its tab's")
  const own = between(['a', 't1'], { threads: [threads[0]!], counterparts: { a: 'Fix login', t1: 'A' }, topic: 'Fix login' })
  assert.equal(tabName(own, bots, ['t1', 'a']), '⇄ A')
})
