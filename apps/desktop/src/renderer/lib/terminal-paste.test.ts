import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { TerminalPasteOutcome } from '../../shared/analytics.ts'
import { pastesInTerminal, watchPastes } from './terminal-paste.ts'

const key = (held: Partial<KeyboardEvent> = {}) => ({ type: 'keydown', key: 'v', ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, ...held })

test('Ctrl+V pastes a code into a sign-in terminal on Windows and Linux', () => {
  assert.equal(pastesInTerminal(key(), 'win32', 'setup'), true)
  assert.equal(pastesInTerminal(key(), 'linux', 'setup'), true)
  assert.equal(pastesInTerminal(key({ key: 'V' }), 'linux', 'setup'), true, 'with caps lock on')
})

test('in a shell Ctrl+V pastes on Windows, and stays the program\'s on Linux, where Ctrl+Shift+V pastes', () => {
  assert.equal(pastesInTerminal(key(), 'win32', 'shell'), true)
  assert.equal(pastesInTerminal(key(), 'linux', 'shell'), false)
  assert.equal(pastesInTerminal(key({ key: 'V', shiftKey: true }), 'linux', 'shell'), true)
})

test('every other key goes to the program', () => {
  assert.equal(pastesInTerminal(key(), 'darwin', 'setup'), false, 'macOS pastes with ⌘V')
  assert.equal(pastesInTerminal(key({ altKey: true }), 'win32', 'setup'), false, 'AltGr+V types a letter')
  assert.equal(pastesInTerminal(key({ ctrlKey: false }), 'win32', 'setup'), false)
  assert.equal(pastesInTerminal(key({ key: 'c' }), 'win32', 'setup'), false)
  assert.equal(pastesInTerminal(key({ type: 'keyup' }), 'win32', 'setup'), false)
})

test('a paste ends as done, empty, failed or ignored, and typing counts as none', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const ended: TerminalPasteOutcome[] = []
  const pastes = watchPastes((outcome) => ended.push(outcome))
  pastes.sent(Promise.resolve(true))
  await Promise.resolve()
  assert.deepEqual(ended, [], 'a typed key')

  pastes.keyed()
  pastes.arrived('code')
  pastes.sent(Promise.resolve(true))
  await Promise.resolve()
  pastes.arrived('code')
  pastes.sent(Promise.resolve(false))
  await Promise.resolve()
  pastes.keyed()
  pastes.arrived('')
  t.mock.timers.tick(5000)
  assert.deepEqual(ended, ['done', 'failed', 'empty'])

  pastes.keyed()
  t.mock.timers.tick(5000)
  assert.deepEqual(ended.slice(3), ['ignored'])
  pastes.keyed()
  pastes.stop()
  t.mock.timers.tick(5000)
  assert.equal(ended.length, 4, 'nothing after it closed')
})
