import assert from 'node:assert/strict'
import { test } from 'node:test'
import { SIGN_IN_ENDED, installedStatus, lastError, reconnectAction } from './installed-connector.ts'
import type { ConnectorDetails, InstalledConnector } from './market-models.ts'

const listed = (extra: Partial<InstalledConnector> = {}): InstalledConnector =>
  ({ id: 'posthog', name: 'PostHog', description: '', kind: 'remote', keys: ['Authorization'], auth: 'none', ...extra })
const page = (extra: Partial<ConnectorDetails> = {}): ConnectorDetails =>
  ({ id: 'posthog', name: 'PostHog', source: 'remote', signIn: 'key', keys: ['Authorization'], auth: 'none', needsReconnect: false, tools: [], toolCount: 0, ...extra })
const refused = { state: 'rejected' as const, status: 401, error: 'The server refused the saved credential (401 Unauthorized).', at: 1 }

test('a key the server refused reads Reconnect, not healthy', () => {
  assert.deepEqual(installedStatus(listed({ needsReconnect: true, health: refused }), null, true), { kind: 'reconnect', detail: refused.error })
  assert.deepEqual(installedStatus(listed(), page({ needsReconnect: true, health: refused }), false), { kind: 'reconnect', detail: refused.error })
  assert.deepEqual(installedStatus(listed({ needsReconnect: true, auth: 'signedOut' }), null, false), { kind: 'reconnect', detail: SIGN_IN_ENDED })
})

test('the card checks, then says what the check found', () => {
  assert.deepEqual(installedStatus(listed(), null, true), { kind: 'checking' })
  assert.deepEqual(installedStatus(listed(), page(), false), { kind: 'connected' })
  assert.deepEqual(installedStatus(listed(), page({ error: 'Connector setup timed out.', toolCount: null }), false), { kind: 'problem', detail: 'Connector setup timed out.' })
  const down = { state: 'failed' as const, status: 503, error: 'The server answered 503 Service Unavailable.', at: 1 }
  assert.deepEqual(installedStatus(listed({ health: down }), null, false), { kind: 'problem', detail: down.error })
  assert.equal(lastError(page({ health: down })), down.error)
  assert.equal(lastError(page()), null)
})

test('Reconnect signs in again, replaces the key, or checks again', () => {
  assert.equal(reconnectAction(listed(), null), 'replaceKey')
  assert.equal(reconnectAction(listed({ auth: 'signedOut', keys: [] }), null), 'signIn')
  assert.equal(reconnectAction(listed({ keys: [] }), null), 'checkAgain')
  assert.equal(reconnectAction(listed(), page({ signIn: 'oauth' })), 'signIn')
  assert.equal(reconnectAction(listed(), page({ signIn: 'none' })), 'checkAgain')
})
