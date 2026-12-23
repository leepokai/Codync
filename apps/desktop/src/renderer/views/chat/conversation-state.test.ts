import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bot, Conclusion, ConversationLink, Entry, RoundReport } from '../../../shared/models.ts'
import { anchorOf, capsule, cardOf, conclusionCards, conversationOf, joinsCapsule, otherSide, pairName, sidesOf, tabName, twoBots } from './conversation-state.ts'

const notice = (data: Entry['data']): Entry => ({ id: 'n', seq: 1, botId: 'a', rev: 1, kind: 'notice', turn: 1, data, createdAt: 0, updatedAt: 0 })
const link = (status: string, more: Partial<ConversationLink> = {}) => notice({ conversation: { id: 'c', name: 'Dex', status, ...more } })
const settled = (more: Partial<Conclusion> = {}) => notice({ conclusion: { conversation: 'c', from: 'Dex', text: 'Fine.', level: 'ask', ...more } })
const talk = (waiting: number, level = 'auto') => ({ waiting, conversation: { peer: null, level, threads: [] } })

test('a capsule says which way a conversation went, or how many messages there were', () => {
  assert.equal(capsule([link('completed')], undefined).lead, 'Messaged')
  assert.equal(capsule([link('completed', { incoming: true })], undefined).lead, 'From')
  assert.equal(capsule([link('completed'), link('completed', { incoming: true })], undefined).lead, '{count} messages with')
  assert.equal(capsule([link('sent', { lead: 'asked', incoming: true })], undefined).lead, 'Asked by')
  const answered = capsule([link('completed', { lead: 'asked' })], undefined)
  assert.deepEqual([answered.lead, answered.state], ['Asked', 'Answered'])
})

test('it shows working and waiting for you while open, a failure after, and nothing once answered', () => {
  assert.equal(capsule([link('queued')], undefined).state, 'Working')
  assert.equal(capsule([link('completed'), link('sent')], talk(0)).state, 'Working')
  assert.equal(capsule([link('sent')], talk(1)).state, 'Waiting for you')
  assert.equal(capsule([link('completed')], talk(1)).state, null)
  assert.equal(capsule([link('completed')], undefined).failed, false)
  assert.equal(capsule([link('failed'), link('completed')], undefined).failed, true)
  const stopped = capsule([link('cancelled')], undefined)
  assert.deepEqual([stopped.state, stopped.failed], ['Stopped', false])
  assert.deepEqual([capsule([link('cancelled'), link('failed')], undefined).state, capsule([link('cancelled'), link('failed')], undefined).failed], ['Failed', true])
  assert.equal(capsule([link('cancelled'), settled()], undefined).state, 'Settled')
})

test('handed out work stands as its task does, whatever came of a question on the way', () => {
  const handed = link('completed', { lead: 'handedOut' })
  const lost = link('failed', { lead: 'asked', incoming: true })
  const { lead, failed, state } = capsule([handed, lost], undefined)
  assert.deepEqual([lead, failed, state], ['Handed out', false, null])
  assert.equal(capsule([link('failed', { lead: 'handedOut' })], undefined).failed, true)
  const stopped = capsule([link('cancelled', { lead: 'handedOut' })], undefined)
  assert.deepEqual([stopped.state, stopped.failed], ['Stopped', false])
})

test('what a conversation settled on closes its capsule, at the level it was said', () => {
  const done = capsule([link('completed'), settled()], talk(0))
  assert.deepEqual([done.state, done.level, done.conclusion?.text], ['Settled', 'ask', 'Fine.'])
  assert.equal(capsule([link('completed')], talk(0)).level, 'auto', 'else as the conversation is now')
  assert.equal(capsule([settled()], undefined).name, 'Dex')
  assert.equal(joinsCapsule([link('completed')], settled()), true)
  assert.equal(joinsCapsule([link('completed'), settled()], link('sent')), false, 'a later message starts another')
  const alone = settled({ conversation: '' })
  assert.equal(conversationOf(alone), '')
  assert.equal(joinsCapsule([alone], alone), false, 'reports without a conversation never join')
})

test('settled, a capsule says what it was about in place of its leading words', () => {
  const said = settled({ topic: 'Friday launch' })
  const done = capsule([link('completed'), said], talk(0))
  assert.deepEqual([done.lead, done.topic, done.state], [null, 'Friday launch', 'Settled'])
  assert.equal(capsule([link('completed'), settled()], talk(0)).topic, null, 'a side that named no topic')
  const open = capsule([link('completed')], talk(0))
  assert.deepEqual([open.lead, open.topic], ['Messaged', null], 'as before while it goes on')
})

test('settled work that was handed out says Done or Failed, by its own title alone', () => {
  const handed = (status: string) => link(status, { lead: 'handedOut', name: 'Translations' })
  const said = settled({ topic: 'Twelve lines' })
  const done = capsule([handed('completed'), said], undefined)
  assert.deepEqual([done.lead, done.name, done.topic, done.state], [null, 'Translations', null, 'Done'])
  assert.equal(capsule([handed('failed'), said], undefined).state, 'Failed')
  const working = capsule([handed('sent'), said], undefined)
  assert.deepEqual([working.lead, working.state], ['Handed out', 'Working'], 'a question on the way settled, the work goes on')
  const alone = (failed: boolean) => capsule([settled({ conversation: '', failed })], undefined)
  assert.deepEqual([alone(false).state, alone(true).state], ['Done', 'Failed'], 'a report that came home alone')
  assert.equal(capsule([link('completed'), settled({ failed: true })], undefined).failed, true)
})

test('a capsule opens its page at what it settled on, not at the message the run began with', () => {
  const at = (entry: Entry, conversationAnchor?: string): Entry => ({ ...entry, data: { ...entry.data, conversationAnchor } })
  const [assigned, followed] = [at(link('completed'), 'assignment'), at(link('completed'), 'follow-up')]
  assert.equal(anchorOf([assigned, followed]), 'assignment')
  assert.equal(anchorOf([assigned, followed, at(settled(), 'answer')]), 'answer')
  assert.equal(anchorOf([assigned, settled()]), 'assignment', 'one with no card there')
  assert.equal(anchorOf([link('completed')]), undefined)
})

test('both sides of one exchange share a card, which says again only what differs', () => {
  const report = (more: Partial<RoundReport>): RoundReport => ({ home: 'a', to: 'Ada', text: 'Fine.', level: 'allow', topic: 'Backups', through: 4, ...more })
  const [card, ...more] = conclusionCards([report({}), report({ home: 'b', to: 'Bo', delivery: 'history' }), report({ through: 9, topic: null })], ' Fine. ')
  assert.deepEqual([card!.topic, card!.failed, more.length], ['Backups', false, 1])
  assert.deepEqual(card!.parts.map((p) => [p.report.to, p.topic, p.same]), [['Ada', null, true], ['Bo', null, true]])
  assert.equal(more[0]!.topic, null, 'called Conclusion')
  const [apart] = conclusionCards([report({}), report({ home: 'b', topic: 'Schedule', failed: true })], 'Else')
  assert.deepEqual([apart!.parts[1]!.topic, apart!.parts[1]!.same, apart!.failed], ['Schedule', false, true])
  const alone = cardOf(settled({ conversation: '', topic: 'Backups', to: 'Ada' }).data.conclusion!, true)
  assert.deepEqual([alone.topic, alone.failed, alone.parts[0]!.report.to, alone.parts[0]!.report.text, alone.parts[0]!.report.level], ['Backups', true, 'Ada', 'Fine.', 'ask'])
})

test('capsules use the other side of the actual lane, including two threads of one bot', () => {
  const conversation = { waiting: 0, conversation: { ...talk(0).conversation, counterparts: { a: '#1425 docs cleanup', b: 'Tests' } } }
  const entry = settled({ from: 'Owner' })
  assert.equal(capsule([entry], conversation).name, '#1425 docs cleanup')
  const relay: Entry = { ...link('completed'), kind: 'user', botId: 'b' }
  assert.equal(conversationOf(relay), null)
  relay.data.from = 'host'
  assert.equal(conversationOf(relay), 'c')
  assert.equal(capsule([relay], conversation).name, 'Tests')
  assert.equal(joinsCapsule([relay], relay), true)
  assert.equal(joinsCapsule([relay, entry], relay), false)
})

test('a capsule shows the mark of the side it names, in a chat and in a thread that is a side or not', () => {
  const side = (members: string[], more: Partial<ConversationLink>, lane = 't', peer: { id: string; name: string } | null = null) =>
    otherSide([{ ...link('completed', more), botId: lane }], { members, conversation: { peer, level: null, threads: [] } }, 'a')
  const asked = { lead: 'asked' } as const
  const answer = { incoming: true }
  assert.equal(side(['a', 'b'], {}, 'a'), 'b', "the bot's own chat")
  assert.equal(side(['a', 't'], asked), 'a', "its own bot's chat")
  assert.equal(side(['t', 'u'], answer), 'u', 'another thread')
  assert.equal(side(['b', 't'], {}), 'b', 'another bot')
  // Not a side itself: the conversation its task came from, where its own bot answers.
  assert.equal(side(['b', 'a'], asked), 'a')
  assert.equal(side(['b', 'a'], answer), 'a')
  assert.equal(side(['a', 'b'], {}), 'b', 'what its bot wrote for it')
  assert.equal(side(['b'], answer, 't', { id: 'app:cursor', name: 'Cursor' }), 'b', "an outside app's thread")
  assert.equal(side(['a'], answer, 't', { id: 'b2@desk', name: 'Owen on desk' }), undefined, 'a bot on another computer')
})

test('a historical capsule never borrows the only known name from the opposite lane', () => {
  const partial = { waiting: 0, conversation: { ...talk(0).conversation, counterparts: { b: 'Other task' } } }
  const original = link('completed', { name: '#1425 docs cleanup', incoming: true })
  const result = settled({ from: 'Coordinator' })
  const grouped = capsule([original, result], partial)
  assert.equal(grouped.name, '#1425 docs cleanup')
  assert.equal(grouped.state, 'Settled')
  assert.equal(grouped.count, 1)
  assert.equal(grouped.level, 'ask')
  assert.equal(conversationOf(original), conversationOf(result))
  assert.equal(joinsCapsule([original, result], original), false)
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
