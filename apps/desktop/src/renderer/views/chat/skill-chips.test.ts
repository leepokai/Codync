import assert from 'node:assert/strict'
import { test } from 'node:test'
import { draftPieces, nodesText, removedChip, sentPieces, slashTrigger, skillInsert, type ChipSkill, type NodeLike } from './skill-chips.ts'

/** Codync's skills `ids`, and the agent's own `agent`, as the composer draws them. */
const chipsOf = (ids: string[], agent: string[] = []) => new Map<string, ChipSkill>([
  ...ids.map((id) => [id, { title: id, detail: '', source: 'codync' }] as const),
  ...agent.map((id) => [id, { title: id, detail: '', source: 'agent' }] as const),
])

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
  assert.equal(skillInsert('use /eg now', mid, 'ego-browser'), '/ego-browser')
  const end = slashTrigger('use /eg', 7)!
  assert.equal(skillInsert('use /eg', end, 'ego-browser'), '/ego-browser ')
})

test('a skill the bot has on becomes a chip wherever it stands as a word, and the pieces join back', () => {
  const skills = chipsOf(['pdf', 'ego-browser'], ['tidy'])
  const draft = '/pdf merge\nthen /ego-browser and/pdf /pdfx https://a/pdf /pdf'
  const pieces = draftPieces(draft, skills)
  assert.deepEqual(pieces.filter((p) => p.kind === 'skill').map((p) => p.text), ['/pdf', '/ego-browser', '/pdf'])
  assert.equal(pieces.map((p) => p.text).join(''), draft)
  assert.deepEqual(draftPieces('/compact now', skills), [{ kind: 'text', text: '/compact now' }], 'not a skill')
  assert.deepEqual(draftPieces('/compact keep /pdf', skills), [{ kind: 'text', text: '/compact keep /pdf' }], 'the agent\'s own command goes as typed')
  assert.deepEqual(draftPieces('', skills), [])
  assert.deepEqual(draftPieces('fix /tidy with /pdf', skills).filter((p) => p.kind === 'skill').map((p) => p.id), ['tidy', 'pdf'], 'the agent\'s skill later in the text')
  assert.deepEqual(draftPieces('/tidy this with /pdf', skills), [{ kind: 'skill', id: 'tidy', text: '/tidy' }, { kind: 'text', text: ' this with /pdf' }], 'starting it, the agent\'s skill is a chip that goes as typed, so nothing after it asks')
  assert.deepEqual(draftPieces('/tidy', skills), [{ kind: 'skill', id: 'tidy', text: '/tidy' }], 'typed in full')
  const plugin = chipsOf([], ['eli5:eli5'])
  assert.deepEqual(draftPieces('/eli5:eli5 this', plugin), [{ kind: 'skill', id: 'eli5:eli5', text: '/eli5:eli5' }, { kind: 'text', text: ' this' }], 'a plugin\'s skill leads as one chip')
  assert.equal(sentPieces('/eli5:eli5 this', plugin, false).filter((p) => p.kind === 'skill').length, 1, 'and in the sent bubble')
})

test('a sent message from the host or an outside app reads only a leading skill', () => {
  const skills = chipsOf(['pdf'])
  const chips = (written: boolean) => sentPieces('/pdf with /pdf', skills, written).filter((p) => p.kind === 'skill').length
  assert.equal(chips(false), 2)
  assert.equal(chips(true), 1)
  assert.equal(sentPieces('/pdf with /pdf', skills, true).map((p) => p.text).join(''), '/pdf with /pdf')
})

test('taking a chip out says where it stood', () => {
  const skills = chipsOf(['pdf'])
  assert.equal(removedChip('/pdf merge', 'merge', skills), 'start')
  assert.equal(removedChip('merge /pdf now', 'merge  now', skills), 'text')
  assert.equal(removedChip('/pdf merge', '/pdf merges', skills), null)
})

const text = (t: string): NodeLike => ({ nodeType: 3, nodeName: '#text', textContent: t, childNodes: [] })
const chip = (id: string, shown: string): NodeLike => ({ nodeType: 1, nodeName: 'SPAN', textContent: shown, childNodes: [text(shown)], dataset: { skill: id } })
const el = (name: string, children: NodeLike[] = [], dataset = {}): NodeLike => ({ nodeType: 1, nodeName: name, textContent: '', childNodes: children, dataset })

test('the box reads a chip back as the text it sends, not the name it shows', () => {
  assert.equal(nodesText([text('ask '), chip('ego-browser', 'Ego Browser'), text(' to look')]), 'ask /ego-browser to look')
  assert.equal(nodesText([text('one'), el('BR'), text('two\n'), el('BR')]), 'one\ntwo\n', 'a last line break adds nothing')
  assert.equal(nodesText([text('one\n/'), el('BR')]), 'one\n/', 'not even after typing on the empty line')
  assert.equal(nodesText([text('one'), el('DIV', [text('two')])]), 'one\ntwo', 'a block is a line')
})
