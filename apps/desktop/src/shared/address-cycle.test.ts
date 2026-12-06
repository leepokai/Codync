import assert from 'node:assert/strict'
import { test } from 'node:test'
import { rotating } from './address-cycle.ts'

/**
 * `channelFor` gives its `dial` this function, so these are the addresses a reconnect actually tries: a regression
 * back to `addresses[0]` fails the second and third calls here.
 */
test('a dial after a failed attempt moves to the next address, and wraps', () => {
  const next = rotating(['ws://lan/1', 'ws://netbird/1', 'ws://tailscale/1'])
  assert.deepEqual([next(), next(), next(), next()], ['ws://lan/1', 'ws://netbird/1', 'ws://tailscale/1', 'ws://lan/1'])
})

test('a channel given one address (a pairing) keeps dialing it', () => {
  const next = rotating(['ws://only/1'])
  assert.deepEqual([next(), next(), next()], ['ws://only/1', 'ws://only/1', 'ws://only/1'])
})

test('no addresses yields an empty dial rather than throwing', () => {
  assert.equal(rotating([])(), '')
})
