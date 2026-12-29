import assert from 'node:assert/strict'
import { test } from 'node:test'
import { browserControlNote, browserNote } from './browser-state.ts'

const same = (text: string) => text

test('the switch says what turning it on brings, and why it cannot be', () => {
  assert.match(browserNote({ supported: true, setup: { state: 'missing' } }, same), /never touched\. The first time/)
  assert.doesNotMatch(browserNote({ supported: true, setup: { state: 'ready' } }, same), /230 MB/)
  assert.equal(browserNote({ supported: false, setup: { state: 'missing' } }, same), "There's no browser for this kind of computer.")
})

test('the view says who has the browser, also when the user took it over in another chat', () => {
  assert.match(browserControlNote('bot', 'Pilot', same), /^Pilot is using it/)
  assert.match(browserControlNote('user', 'Pilot', same), /^You have it\. Pilot waits/)
  assert.match(browserControlNote('elsewhere', 'Pilot', same), /^You have it in another chat or thread of Pilot/)
})
