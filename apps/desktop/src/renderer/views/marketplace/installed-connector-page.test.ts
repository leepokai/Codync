import assert from 'node:assert/strict'
import { test } from 'node:test'
import { InstalledConnectorPage, type ConnectorPageHost } from './installed-connector-page.ts'
import { signInFinished, type ConnectorDetails, type InstalledConnector } from './market-models.ts'

const listed = (extra: Partial<InstalledConnector> = {}): InstalledConnector =>
  ({ id: 'linear', name: 'Linear', description: '', kind: 'remote', keys: [], auth: 'signedIn', ...extra })
const page = (extra: Partial<ConnectorDetails> = {}): ConnectorDetails =>
  ({ id: 'linear', name: 'Linear', source: 'remote', signIn: 'oauth', keys: [], auth: 'signedIn', needsReconnect: false, tools: [], toolCount: 0, ...extra })

function host(over: Partial<ConnectorPageHost> & { listing?: InstalledConnector }): ConnectorPageHost & { calls: string[] } {
  const calls: string[] = []
  return {
    calls,
    installed: () => over.listing,
    refresh: async () => void calls.push('refresh'),
    details: over.details ?? (async () => page()),
    signIn: over.signIn ?? (async () => (calls.push('signIn'), true)),
  }
}

test('a page whose check request fails says Connection problem, not Connected', async () => {
  const model = new InstalledConnectorPage(host({ details: async () => { throw new Error('unknown method') } }), listed())
  await model.load()
  assert.deepEqual(model.status, { kind: 'problem', detail: 'unknown method' })
})

test('Reconnect on a signed-in but refused connector reloads only after its new sign-in', async () => {
  const refused = { state: 'rejected' as const, status: 401, error: 'refused', at: 1 }
  let signedIn = false
  const h = host({
    listing: listed({ needsReconnect: true, health: refused }),
    details: async () => (signedIn ? page() : page({ needsReconnect: true, health: refused })),
    signIn: async () => {
      await new Promise((r) => setTimeout(r, 10))
      signedIn = true
      return true
    },
  })
  const model = new InstalledConnectorPage(h, listed({ needsReconnect: true, health: refused }))
  await model.load()
  assert.equal(model.status.kind, 'reconnect')
  await model.reconnect()
  assert.equal(model.details?.needsReconnect, false, 'the page reloaded after the sign-in finished')
})

test('a started sign-in finishes only once the refusal is cleared', () => {
  assert.equal(signInFinished(listed({ needsReconnect: true })), false)
  assert.equal(signInFinished(listed({ needsReconnect: false })), true)
  assert.equal(signInFinished(listed()), true, 'a host without needsReconnect: signed in is enough')
  assert.equal(signInFinished(listed({ auth: 'signedOut' })), false)
  assert.equal(signInFinished(undefined), false)
})

test("opening from the row's Reconnect on a connector with no sign-in checks it once", async () => {
  let checks = 0
  const h = host({ listing: listed({ auth: 'none' }), details: async () => (checks++, page({ signIn: 'none', auth: 'none' })) })
  const model = new InstalledConnectorPage(h, listed({ auth: 'none' }))
  await model.open(true)
  assert.equal(checks, 1)
  assert.equal(model.replacingKey, false)
})

test("opening from the row's Reconnect on a key connector checks first, then asks for the keys", async () => {
  const h = host({ listing: listed({ auth: 'none', keys: ['KEY'] }), details: async () => page({ signIn: 'key', keys: ['KEY'], auth: 'none' }) })
  const model = new InstalledConnectorPage(h, listed({ auth: 'none', keys: ['KEY'] }))
  await model.open(true)
  assert.equal(model.replacingKey, true)
})
