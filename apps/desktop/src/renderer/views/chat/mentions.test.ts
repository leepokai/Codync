import assert from 'node:assert/strict'
import { test } from 'node:test'
import { normalizeBot } from '../../../shared/models.ts'
import { mentionSuggestions, returnMentions, selectedMention, withMention, withMentionChip } from './mentions.ts'

const member = (name: string) => normalizeBot({ id: name, name })
const suggested = (draft: string, ...names: string[]) => mentionSuggestions(draft, names.map(member)).map((m) => m.name)

test('a mention starts after a space and stays short and on one line', () => {
  assert.deepEqual(suggested('@', 'Ada', 'Bo'), ['Ada', 'Bo'])
  assert.deepEqual(suggested('hi @AD', 'Ada', 'Bo'), ['Ada'])
  assert.deepEqual(suggested('mail@host', 'host'), [])
  assert.deepEqual(suggested(`@${'x'.repeat(25)}`, 'x'.repeat(30)), [])
  assert.deepEqual(suggested('@Ada\nnext', 'Ada\nnext'), [])
})

test('an @ followed by a space is ordinary text', () => {
  assert.deepEqual(suggested('meet @ home', 'My Home'), [])
  assert.deepEqual(suggested('meet @ ', 'My Home'), [])
})

test('a full name and its space end the list, but a longer name can still be typed', () => {
  assert.deepEqual(suggested('@Alpha ', 'Alpha', 'Alpha Two'), [])
  assert.deepEqual(suggested('@alpha ', 'Alpha', 'Alpha Two'), [])
  assert.deepEqual(suggested('@Review ', 'Review', 'Code Review Bot'), [])
  assert.deepEqual(suggested('@Alpha', 'Alpha', 'Alpha Two'), ['Alpha', 'Alpha Two'])
  assert.deepEqual(suggested('@Alpha T', 'Alpha', 'Alpha Two'), ['Alpha Two'])
  assert.deepEqual(suggested('@Code ', 'Codex', 'Code Review'), ['Code Review'], 'no member is called just Code')
})

test('picking replaces the @partial and leaves room for the message', () => {
  assert.equal(withMention('@', member('Ada')), '@Ada ')
  assert.equal(withMention('ask me@home then @ad', member('Ada')), 'ask me@home then @Ada ')
})

test('Return picks a member, but sends a whole @all or @everyone', () => {
  const allen = member('Allen')
  assert.equal(returnMentions(allen, '@al'), true)
  assert.equal(returnMentions(allen, '@allen'), true)
  for (const draft of ['@all', 'thanks @ALL', '@everyone', '@all ']) assert.equal(returnMentions(allen, draft), false, draft)
})

test('a member chip writes one explicit @name at the front and stays idempotent', () => {
  const ada = member('Ada')
  const bo = member('Bo')
  const members = [ada, bo]
  assert.equal(withMentionChip('', members, ada), '@Ada ')
  assert.equal(withMentionChip('check the build', members, ada), '@Ada check the build')
  assert.equal(withMentionChip('@Bo please review', members, ada), '@Ada please review')
  assert.equal(withMentionChip('@all please review', members, ada), '@Ada please review')
  assert.equal(withMentionChip('@Ada please review', members, ada), '@Ada please review', 'the same chip keeps the draft')
  assert.equal(withMentionChip('@', members, ada), '@Ada ', 'a trailing @ is completed in place')
})

test('switching a chip preserves the message text and trailing whitespace', () => {
  const ada = member('Ada')
  const bo = member('Bo')
  const members = [ada, bo]
  assert.equal(withMentionChip('@Bo test this\n\n', members, ada), '@Ada test this\n\n')
  assert.equal(withMentionChip('@Bo\ttry this', members, ada), '@Ada try this')
  assert.equal(withMentionChip('keep these spaces  \n', members, ada), '@Ada keep these spaces  \n')
})

test('a chip replaces the longest leading member name, independent of roster order', () => {
  const alpha = member('Alpha')
  const longer = member('Alpha Two')
  const bo = member('Bo')
  const members = [alpha, longer, bo]
  assert.equal(withMentionChip('@Alpha Two please review', members, bo), '@Bo please review')
  assert.equal(selectedMention('@Alpha Two please review', members)?.id, 'Alpha Two')
  assert.equal(withMentionChip('@Alpha Two please review', members, longer), '@Alpha Two please review')
})

test('a chip completes a multiword partial without discarding earlier text', () => {
  const alpha = member('Alpha Two')
  const bo = member('Bo')
  assert.equal(withMentionChip('ship @Alpha T', [alpha, bo], alpha), 'ship @Alpha Two ')
})

test('the active chip follows the explicit @name at the front of the draft', () => {
  const ada = member('Ada')
  const bo = member('Bo')
  const members = [ada, bo]
  assert.equal(selectedMention('@Ada please review', members)?.id, 'Ada')
  assert.equal(selectedMention('@ada please review', members)?.id, 'Ada')
  assert.equal(selectedMention('@all please review', members), null)
  assert.equal(selectedMention('please ask @Ada', members), null)
})

test('a chip replaces leading mentions followed by a newline or punctuation', () => {
  const ada = member('Ada')
  const bo = member('Bo')
  const members = [ada, bo]
  assert.equal(withMentionChip('@Bo\nreview this', members, ada), '@Ada\nreview this')
  assert.equal(withMentionChip('@Bo: please check', members, ada), '@Ada: please check')
  assert.equal(withMentionChip('@Bo, please check', members, ada), '@Ada, please check')
  assert.equal(withMentionChip('@all\nreview this', members, ada), '@Ada\nreview this')
  assert.equal(selectedMention('@Bo\nreview this', members)?.id, 'Bo')
  assert.equal(selectedMention('@Bo: please check', members)?.id, 'Bo')
})

test('a chip recognizes host first-word and spaceless aliases without double-mentioning', () => {
  const alpha = member('Alpha Two')
  const bo = member('Bo')
  const members = [alpha, bo]
  assert.equal(selectedMention('@Alpha review this', members)?.id, 'Alpha Two')
  assert.equal(selectedMention('@AlphaTwo review this', members)?.id, 'Alpha Two')
  assert.equal(withMentionChip('@Alpha review this', members, bo), '@Bo review this')
  assert.equal(withMentionChip('@AlphaTwo: review this', members, bo), '@Bo: review this')
  assert.equal(withMentionChip('@Alpha review this', members, alpha), '@Alpha Two review this')

  const shortAlpha = member('Alpha')
  assert.equal(selectedMention('@Alpha review this', [alpha, shortAlpha, bo])?.id, 'Alpha')
})

test('a chip leaves an unmatched trailing @tag intact and prepends the mention', () => {
  const ada = member('Ada')
  const bo = member('Bo')
  const members = [ada, bo]
  assert.equal(withMentionChip('deploy as @release-owner', members, ada), '@Ada deploy as @release-owner')
  assert.equal(withMentionChip('@Bo deploy as @todo', members, ada), '@Ada deploy as @todo')
})

test('a chip replaces leading mentions containing Unicode case folding without eating newlines', () => {
  const ipek = member('İpek Bot')
  const bo = member('Bo')
  const members = [ipek, bo]
  assert.equal(withMentionChip('@İpek\nreview this', members, bo), '@Bo\nreview this')
  assert.equal(withMentionChip('@İpek Bot\nreview this', members, bo), '@Bo\nreview this')
  assert.equal(selectedMention('@İpek\nreview this', members)?.id, 'İpek Bot')
  assert.equal(selectedMention('@İpek Bot\nreview this', members)?.id, 'İpek Bot')
})
