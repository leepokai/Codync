import test from 'node:test'
import assert from 'node:assert/strict'
import { shareAddress, recipients } from './browser-share.ts'

test('the exact confirmation URL leaves private parameters and credentials behind', () => {
  assert.equal(shareAddress('https://example.org/a?token=private#notes'), 'https://example.org/a')
  assert.equal(shareAddress('http://localhost:1234'), 'http://localhost:1234/')
  for (const address of ['data:,x', 'https://me:secret@host/', 'file:///x', 'bad']) assert.equal(shareAddress(address), null)
})

test('offline and older hosts are not offered even when the bot is enabled', () => {
  const store = { shownConnection: { kind: 'online' }, browser: { setup: { state: 'ready' }, shareAddress: true },
    bots: new Map([['a', { id: 'a', name: 'Shop', browser: true, work: [{ thread: 't', status: 'working', title: 'Test' }] }]]) }
  const ids = () => recipients([store] as unknown as Parameters<typeof recipients>[0]).map((c) => c.id)
  assert.deepEqual(ids(), ['a', 't'])
  store.browser.shareAddress = false
  assert.deepEqual(ids(), [])
  store.browser.shareAddress = true
  store.shownConnection.kind = 'offline'
  assert.deepEqual(ids(), [])
})
