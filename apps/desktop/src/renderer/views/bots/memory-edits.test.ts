import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ImportNote } from '../../store/memory-store'
import { canEditMemory, estimateTokens, importGroups, noteTokens, pickedAtFirst, skipReason, warningTexts } from './memory-edits.ts'

test('tokens are estimated as the host does: one per CJK character, one per four others', () => {
  assert.equal(estimateTokens(''), 0)
  assert.equal(estimateTokens('abcd'), 1)
  assert.equal(estimateTokens('abcde'), 2)
  assert.equal(estimateTokens('台北時間'), 4)
  assert.equal(estimateTokens('住在台北 ok'), 5)
  assert.equal(estimateTokens('한국어'), 3)
  // An extension B character is one, not two UTF-16 units.
  assert.equal(estimateTokens('𠀀'), 1)
  // A note counts its frontmatter too, as the file it becomes.
  assert.equal(noteTokens('', ''), estimateTokens('---\ndescription: \n---\n\n\n'))
})

test("a save's warnings say what they mean, unknown ones left out", () => {
  assert.deepEqual(warningTexts(undefined), [])
  assert.deepEqual(warningTexts(['full', 'too_long', 'new_code']), [
    'Saved. MEMORY.md is over its size; dreaming will move detail into notes.',
    'Saved. This line is long for MEMORY.md.',
  ])
  assert.deepEqual(warningTexts(['file_too_long']), ['Saved. This note is over 2,000 tokens.'])
})

const note = (file: string, type: string, imported = false): ImportNote =>
  ({ file, type, description: file, tokens: 10, as: file, shared: false, imported })

test("the import groups Claude Code's notes by type, and picks what it hasn't brought in", () => {
  const notes = [note('a.md', 'user'), note('b.md', 'project'), note('c.md', 'feedback'), note('d.md', 'project', true)]
  assert.deepEqual(importGroups(notes).map((g) => [g.title, g.notes.map((n) => n.file)]), [
    ['Feedback', ['c.md']], ['Project', ['b.md', 'd.md']], ['About you', ['a.md']],
  ])
  assert.equal(pickedAtFirst(notes[1], true), true)
  assert.equal(pickedAtFirst(notes[3], true), false)
  assert.equal(pickedAtFirst(notes[0], true), true)
  assert.equal(pickedAtFirst(notes[0], false), false)
})

test('skipped notes say why in words', () => {
  for (const r of ['secret', 'instruction', 'hidden', 'prompt_link']) assert.equal(skipReason(r), 'Refused by the safety check')
  assert.equal(skipReason('about_you'), "This bot doesn't use what your bots share")
  assert.equal(skipReason('exists'), 'A note with that name exists')
  assert.equal(skipReason('not_found'), "Couldn't import")
})

test('only a host with the edit methods offers them', () => {
  assert.equal(canEditMemory(undefined), false)
  assert.equal(canEditMemory('2.58.2'), false)
  assert.equal(canEditMemory('2.58.3'), true)
})
