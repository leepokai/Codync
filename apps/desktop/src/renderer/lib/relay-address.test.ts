import assert from 'node:assert/strict'
import test from 'node:test'
import { isWebLink } from '../../shared/links.ts'
import * as relayAddress from './relay-address.ts'

test('the private relay setup guide points to the official repository guide over HTTPS', () => {
  assert.equal(relayAddress.PRIVATE_RELAY_GUIDE, 'https://github.com/leepokai/Codync/tree/dev/private-relay')
  assert.equal(isWebLink(relayAddress.PRIVATE_RELAY_GUIDE), true)
})

test('a typed relay address is stored only when it changes', () => {
  assert.equal(relayAddress.relayAddressToSave('  https://relay.example.com/  ', 'https://relay.example.com'), null)
  assert.equal(relayAddress.relayAddressToSave('https://relay.example.com///', 'https://relay.example.com'), null)
  assert.equal(relayAddress.relayAddressToSave('   ', null), null)
  assert.equal(relayAddress.relayAddressToSave('https://other.example', 'https://relay.example.com'), 'https://other.example')
  assert.equal(relayAddress.relayAddressToSave('  ', 'https://relay.example.com'), '')
})
