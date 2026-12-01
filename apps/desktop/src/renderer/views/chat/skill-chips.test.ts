import assert from 'node:assert/strict'
import { test } from 'node:test'
import { draftPieces, nodesText, slashTrigger, withSkill, type NodeLike } from './skill-chips.ts'

test('a slash opens the list at the start, after a space or at a line start, not inside a word or URL', () => {
  assert.deepEqual(slashTrigger('/', 1), { start: 0, end: 1, query: '', whole: true })
  assert.deepEqual(slashTrigger('/pd', 3), { start: 0, end: 3, query: 'pd', whole: true })
  assert.deepEqual(slashTrigger('open it with /ego', 17), { start: 13, end: 17, query: 'ego', whole: false })
  assert.deepEqual(slashTrigger('hi\n/', 4), { start: 3, end: 4, query: '', whole: false })
  assert.deepEqual(slashTrigger('use /pd now', 7), { start: 4, end: 7, query: 'pd', whole: false }, 'the caret ends the word')
  assert.equal(slashTrigger('/pd more', 3)?.whole, false, 'text after it')
  assert.equal(slashTrigger('and/or', 4), null)
  assert.equal(slashTrigger('see https://a/b', 15), null)
  assert.equal(slashTrigger('/pdf', 2), null, 'the caret inside the word')
  assert.equal(slashTrigger('/pdf merge', 10), null, 'past the name')
  assert.equal(slashTrigger('', 0), null)
})

test('picking a skill puts it in place of the partial, with one space after it', () => {
  const mid = slashTrigger('use /eg now', 7)!
  assert.deepEqual(withSkill('use /eg now', mid, 'ego-browser'), { text: 'use /ego-browser now', insert: '/ego-browser', caret: 16 })
  const end = slashTrigger('use /eg', 7)!
  assert.deepEqual(withSkill('use /eg', end, 'ego-browser'), { text: 'use /ego-browser ', insert: '/ego-browser ', caret: 17 })
})

test('a skill the bot has on becomes a chip wherever it stands as a word, and the pieces join back', () => {
  const skills = new Set(['pdf', 'ego-browser'])
  const draft = '/pdf merge\nthen /ego-browser and/pdf /pdfx https://a/pdf /pdf'
  const pieces = draftPieces(draft, skills)
  assert.deepEqual(pieces.filter((p) => p.kind === 'skill').map((p) => p.text), ['/pdf', '/ego-browser', '/pdf'])
  assert.equal(pieces.map((p) => p.text).join(''), draft)
  assert.deepEqual(draftPieces('/compact now', skills), [{ kind: 'text', text: '/compact now' }], 'not a skill')
  assert.deepEqual(draftPieces('', skills), [])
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
