import assert from 'node:assert/strict'
import { test } from 'node:test'
import { SIGN_IN_ENDED, hasConnectorPage, installedStatus, lastError, reconnectAction, rowAction } from './installed-connector.ts'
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
  assert.deepEqual(installedStatus(listed(), null, false, 'unknown method'), { kind: 'problem', detail: 'unknown method' }, 'a failed request is no Connected')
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

test('an older host keeps its Sign in button and opens no page', () => {
  // A host before 2.62.0 sends no `needsReconnect` and has no `connectorDetails`.
  assert.equal(rowAction(listed({ auth: 'signedOut', keys: [] })), 'signIn')
  assert.equal(rowAction(listed({ canSignIn: true })), 'signIn')
  assert.equal(rowAction(listed({ auth: 'signedOut', keys: [], needsReconnect: true })), 'reconnect')
  assert.equal(rowAction(listed({ needsReconnect: true })), 'reconnect')
  assert.equal(rowAction(listed()), null)
  assert.equal(hasConnectorPage('2.61.3'), false)
  assert.equal(hasConnectorPage(undefined), false)
  assert.equal(hasConnectorPage('2.62.0'), true)
})
