import assert from 'node:assert/strict'
import { test } from 'node:test'
import { commandInsert, draftPieces, nodesText, removedCapsule, sentPieces, slashTrigger, type Capsule, type NodeLike } from './command-capsules.ts'

/** Codync's skills `ids`, the agent's own skills `agent`, and commands that act only leading the message `start`. */
const chipsOf = (ids: string[], agent: string[] = [], start: string[] = []) => new Map<string, Capsule>([
  ...ids.map((id) => [id, { icon: 'book.pages', title: id, detail: '', reach: 'codync' }] as const),
  ...agent.map((id) => [id, { icon: 'doc.text', title: id, detail: '', reach: 'agentSkill' }] as const),
  ...start.map((id) => [id, { icon: 'terminal', title: id, detail: '', reach: 'start' }] as const),
])
const names = (pieces: ReturnType<typeof draftPieces>) => pieces.flatMap((p) => p.kind === 'capsule' ? [p.name] : [])

test('a slash opens the list at the start, after a space or at a line start, not inside a word or URL', () => {
  assert.deepEqual(slashTrigger('/', 1), { start: 0, end: 1, query: '', place: 'wholeDraft' })
  assert.deepEqual(slashTrigger('/pd', 3), { start: 0, end: 3, query: 'pd', place: 'wholeDraft' })
  assert.deepEqual(slashTrigger('open it with /ego', 17), { start: 13, end: 17, query: 'ego', place: 'midText' })
  assert.deepEqual(slashTrigger('hi\n/', 4), { start: 3, end: 4, query: '', place: 'midText' })
  assert.deepEqual(slashTrigger('use /pd now', 7), { start: 4, end: 7, query: 'pd', place: 'midText' }, 'the caret ends the word')
  assert.equal(slashTrigger('/pd more', 3)?.place, 'midText', 'text after it')
  assert.equal(slashTrigger('and/or', 4), null)
  assert.equal(slashTrigger('see https://a/b', 15), null)
  assert.equal(slashTrigger('/pdf', 2), null, 'the caret inside the word')
  assert.equal(slashTrigger('/pdf merge', 10), null, 'past the name')
  assert.equal(slashTrigger('', 0), null)
})

test('picking a skill puts it in place of the partial, with one space after it', () => {
  const mid = slashTrigger('use /eg now', 7)!
  assert.equal(commandInsert('use /eg now', mid, 'ego-browser'), '/ego-browser')
  const end = slashTrigger('use /eg', 7)!
  assert.equal(commandInsert('use /eg', end, 'ego-browser'), '/ego-browser ')
})

test('a skill the bot has on becomes a capsule wherever it stands as a word, and the pieces join back', () => {
  const skills = chipsOf(['pdf', 'ego-browser'], ['tidy'])
  const draft = '/pdf merge\nthen /ego-browser and/pdf /pdfx https://a/pdf /pdf'
  const pieces = draftPieces(draft, skills)
  assert.deepEqual(pieces.filter((p) => p.kind === 'capsule').map((p) => p.text), ['/pdf', '/ego-browser', '/pdf'])
  assert.equal(pieces.map((p) => p.text).join(''), draft)
  assert.deepEqual(draftPieces('/compact now', skills), [{ kind: 'text', text: '/compact now' }], 'a command the chat doesn\'t list')
  assert.deepEqual(draftPieces('', skills), [])
  assert.deepEqual(draftPieces('fix /tidy with /pdf', skills).filter((p) => p.kind === 'capsule').map((p) => p.name), ['tidy', 'pdf'], 'the agent\'s skill later in the text')
  assert.deepEqual(draftPieces('/tidy this with /pdf', skills), [{ kind: 'capsule', name: 'tidy', text: '/tidy' }, { kind: 'text', text: ' this with /pdf' }], 'starting it, the agent\'s skill is a chip that goes as typed, so nothing after it asks')
  assert.deepEqual(draftPieces('/tidy', skills), [{ kind: 'capsule', name: 'tidy', text: '/tidy' }], 'typed in full')
  const plugin = chipsOf([], ['eli5:eli5'])
  assert.deepEqual(draftPieces('/eli5:eli5 this', plugin), [{ kind: 'capsule', name: 'eli5:eli5', text: '/eli5:eli5' }, { kind: 'text', text: ' this' }], 'a plugin\'s skill leads as one chip')
  assert.equal(sentPieces('/eli5:eli5 this', plugin, false).filter((p) => p.kind === 'capsule').length, 1, 'and in the sent bubble')
})

test('any command the chat lists is a capsule leading the draft, and only there; nothing after it counts', () => {
  const capsules = chipsOf(['pdf'], ['tidy'], ['compact', 'plan', 'mcp:github:fix'])
  assert.deepEqual(draftPieces('/compact keep /pdf', capsules), [{ kind: 'capsule', name: 'compact', text: '/compact' }, { kind: 'text', text: ' keep /pdf' }], 'the agent\'s command goes as typed')
  assert.deepEqual(names(draftPieces('/plan the release with /pdf', capsules)), ['plan'], 'a plan thread reads no skill')
  assert.deepEqual(names(draftPieces('/mcp:github:fix 42', capsules)), ['mcp:github:fix'])
  assert.deepEqual(names(draftPieces('fix the /compact endpoint with /pdf', capsules)), ['pdf'], 'a command later in the text does nothing there')
  assert.deepEqual(names(draftPieces('/pdf then /plan and /tidy', capsules)), ['pdf', 'tidy'], 'after Codync\'s skill, skills only')
})

test('a sent message from the host or an outside app reads only a leading skill', () => {
  const skills = chipsOf(['pdf'])
  const chips = (written: boolean) => sentPieces('/pdf with /pdf', skills, written).filter((p) => p.kind === 'capsule').length
  assert.equal(chips(false), 2)
  assert.equal(chips(true), 1)
  assert.equal(sentPieces('/pdf with /pdf', skills, true).map((p) => p.text).join(''), '/pdf with /pdf')
})

test('taking a capsule out says where it stood', () => {
  const skills = chipsOf(['pdf'])
  assert.equal(removedCapsule('/pdf merge', 'merge', skills), 'start')
  assert.equal(removedCapsule('merge /pdf now', 'merge  now', skills), 'text')
  assert.equal(removedCapsule('/pdf merge', '/pdf merges', skills), null)
  assert.equal(removedCapsule('/pdf', '/pdf-', skills), null, 'typing on past a name takes nothing out')
})

const text = (t: string): NodeLike => ({ nodeType: 3, nodeName: '#text', textContent: t, childNodes: [] })
const chip = (id: string, shown: string): NodeLike => ({ nodeType: 1, nodeName: 'SPAN', textContent: shown, childNodes: [text(shown)], dataset: { command: id } })
const el = (name: string, children: NodeLike[] = [], dataset = {}): NodeLike => ({ nodeType: 1, nodeName: name, textContent: '', childNodes: children, dataset })

test('the box reads a capsule back as the text it sends, not the name it shows', () => {
  assert.equal(nodesText([text('ask '), chip('ego-browser', 'Ego Browser'), text(' to look')]), 'ask /ego-browser to look')
  assert.equal(nodesText([text('one'), el('BR'), text('two\n'), el('BR')]), 'one\ntwo\n', 'a last line break adds nothing')
  assert.equal(nodesText([text('one\n/'), el('BR')]), 'one\n/', 'not even after typing on the empty line')
  assert.equal(nodesText([text('one'), el('DIV', [text('two')])]), 'one\ntwo', 'a block is a line')
})
