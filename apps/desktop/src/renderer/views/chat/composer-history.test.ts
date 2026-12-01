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
