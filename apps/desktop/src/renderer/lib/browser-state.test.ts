import assert from 'node:assert/strict'
import { test } from 'node:test'
import { browserNote } from './browser-state.ts'

const same = (text: string) => text

test('the switch says what turning it on brings, and why it cannot be', () => {
  assert.match(browserNote({ supported: true, setup: { state: 'missing' } }, same), /never touched\. The first time/)
  assert.doesNotMatch(browserNote({ supported: true, setup: { state: 'ready' } }, same), /230 MB/)
  assert.equal(browserNote({ supported: false, setup: { state: 'missing' } }, same), "There's no browser for this kind of computer.")
})
