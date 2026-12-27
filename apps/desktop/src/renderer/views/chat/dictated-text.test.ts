import assert from 'node:assert/strict'
import { test } from 'node:test'
import { DictatedText } from './dictated-text.ts'

// The same cases as iOS `DictatedTextTests` and Android's `DictatedTextTest`.

/** The box as the user leaves it after "Fix it" and the words "in the", how "in the parser" finds it, and what the bar's X leaves. */
const changes: [typed: string, next: string, discarded: string][] = [
  ['Fix it in the', 'Fix it in the parser', 'Fix it'],
  // After the words, before them, and into the draft.
  ['Fix it in the today', 'Fix it in the parser today', 'Fix it today'],
  ['Please Fix it in the', 'Please Fix it in the parser', 'Please Fix it'],
  ['Fix this in the', 'Fix this in the parser', 'Fix this'],
  // Into the words: it goes after them, where the next ones don't write over it.
  ['Fix it in X the', 'Fix it in the parserX ', 'Fix it X '],
  // On both sides of them at once, also when the user's own text holds the same words.
  ['Please Fix it in the today', 'Please Fix it in the parser today', 'Please Fix it today'],
  ['Fix this in the today', 'Fix this in the parser today', 'Fix this today'],
  ['See in the log: Fix it in the today', 'See in the log: Fix it in the parser today', 'See in the log: Fix it today'],
  // Out of the draft, where what is left looks like the words' start.
  ['Fix in the', 'Fix in the parser', 'Fix'],
  // All of it gone, or replaced (a queued message brought back).
  ['', 'in the parser', ''],
  ['Never mind', 'Never mind in the parser', 'Never mind'],
  ['What in the world', 'What in the world in the parser', 'What in the world'],
]
for (const [typed, next, discarded] of changes) {
  test(`the user's own text stays: ${JSON.stringify(typed)}`, () => {
    const text = new DictatedText('Fix it')
    assert.equal(text.heard('in the', 'Fix it'), 'Fix it in the')
    assert.equal(text.discarded(typed), discarded)
    assert.equal(text.heard('in the parser', typed), next)
    assert.equal(text.discarded(next), discarded)
  })
}

test('before the first words, what is typed is the draft they go after; a blank draft goes as they come', () => {
  for (const [draft, typed, heard, discarded] of [['', '', 'one', ''], ['', 'Look', 'Look one', 'Look'], ['\n', '\n', 'one', '']] as const) {
    const text = new DictatedText(draft)
    assert.equal(text.heard('one', typed), heard)
    assert.equal(text.discarded(heard), discarded)
  }
})
