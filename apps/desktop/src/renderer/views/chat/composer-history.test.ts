import assert from 'node:assert/strict'
import { test } from 'node:test'
import { EditHistory, type Snapshot } from './composer-history.ts'

const at = (text: string, caret = text.length): Snapshot => ({ text, caret: { start: caret, end: caret } })

test('letters typed in a row undo together, and a space or another edit starts a new step', () => {
  const history = new EditHistory()
  history.record(at(''), 'h')
  history.record(at('h'), 'i')
  history.record(at('hi'), ' ')
  history.record(at('hi '), '/')
  history.record(at('hi /'), null)
  assert.deepEqual(history.undo(at('hi /pdf ')), at('hi /'), 'the picked skill')
  assert.deepEqual(history.undo(at('hi /')), at('hi '))
  assert.deepEqual(history.undo(at('hi ')), at('hi'))
  assert.deepEqual(history.undo(at('hi')), at(''))
  assert.equal(history.undo(at('')), null, 'nothing more to undo')
})

test('redo walks forward again until a new edit', () => {
  const history = new EditHistory()
  history.record(at(''), null)
  history.record(at('one'), null)
  assert.deepEqual(history.undo(at('one two')), at('one'))
  assert.deepEqual(history.redo(at('one')), at('one two'))
  assert.equal(history.redo(at('one two')), null)
  assert.deepEqual(history.undo(at('one two')), at('one'))
  history.record(at('one'), null)
  assert.equal(history.redo(at('one!')), null, 'a new edit drops what was undone')
})

test('a draft replaced from outside forgets the steps', () => {
  const history = new EditHistory()
  history.record(at(''), 'a')
  history.clear()
  assert.equal(history.undo(at('sent')), null)
})

test('typing somewhere else, or over a selection, starts a new step', () => {
  const history = new EditHistory()
  history.record(at(''), 'h')
  history.record(at('h'), 'i')
  history.record(at('hi', 0), 'X')
  assert.deepEqual(history.undo(at('Xhi', 1)), at('hi', 0), 'the caret moved to the start first')
  assert.deepEqual(history.undo(at('hi', 0)), at(''))
  const selected = new EditHistory()
  selected.record(at(''), 'a')
  selected.record({ text: 'a', caret: { start: 0, end: 1 } }, 'b')
  assert.deepEqual(selected.undo(at('b')), { text: 'a', caret: { start: 0, end: 1 } }, 'typing over a selection is its own step')
})
