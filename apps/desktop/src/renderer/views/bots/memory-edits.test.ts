import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ImportNote } from '../../store/memory-store'
import { canEditMemory, estimateTokens, fileLines, importGroups, noteTree, noteTokens, pickedAtFirst, skipReason, warningTexts, dropSaved } from './memory-edits.ts'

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
  assert.deepEqual(warningTexts(['no_description']), ['Saved. This note has no description: add one saying when to read it.'])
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

test('a memory file shows its headings and the notes its lines point at', () => {
  assert.deepEqual(fileLines('## codync\n- Merge by PR → codync/feedback/merge.md\n- a → b, then done\n'), [
    { text: '## codync', heading: true, link: null },
    { text: '- Merge by PR', heading: false, link: 'codync/feedback/merge.md' },
    { text: '- a → b, then done', heading: false, link: null },
  ])
})

test('notes make a tree: folders first, each alphabetical, counting every note inside', () => {
  const tree = noteTree(['z.md', 'work/b.md', 'a.md', 'work/deep/c.md', 'home/d.md'].map((name) => ({ name })))
  assert.deepEqual(tree.files.map((f) => f.name), ['a.md', 'z.md'])
  assert.deepEqual(tree.folders.map((f) => [f.path, f.count]), [['home/', 1], ['work/', 2]])
  assert.deepEqual(tree.folders[1].folders.map((f) => [f.name, f.path, f.count]), [['deep', 'work/deep/', 1]])
})
test('a finished save keeps a draft typed since', () => {
  const sent = { content: 'saved' }
  const drafts = new Map([['a', sent], ['b', { content: 'newer' }]])
  dropSaved(drafts, 'a', sent)
  dropSaved(drafts, 'b', sent)
  assert.deepEqual([...drafts.keys()], ['b'])
})
