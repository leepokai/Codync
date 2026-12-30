import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import path from 'node:path'
import { beforeEach, test } from 'node:test'
import { AuthenticationEnded, BrowserAuthentication } from '../main/browser-authentication.ts'
import * as clerkError from '../main/clerk-error.ts'
import { loadMainModule } from './test-support/main-module.ts'

const opened: string[] = []
const revoked: string[] = []
const dropped: string[] = []
const retries: (() => void)[] = []
let savedSession: string | null = null
const platform = { open: async (url: string) => { opened.push(url) } }
const browser = new BrowserAuthentication((url) => platform.open(url))
const handleURL = (url: string) => browser.handleURL(url)
const issues: string[] = []
beforeEach(() => {
  savedSession = null
  issues.length = 0
  retries.length = 0
})
const newAccount = () => new AccountService((reason) => issues.push(reason))
const runtime = { env: {}, platform: 'win32' }
const app = { getVersion: () => '2.33.1', getPath: () => '/data', isPackaged: true, isDefaultProtocolClient: () => false }
const { AccountService } = loadMainModule<typeof import('../main/account.ts')>('account', {
  'node:events': { EventEmitter }, 'node:fs': { promises: {} }, 'node:path': path,
  electron: { app, ipcMain: {}, safeStorage: {} },
  './auth': { authenticate: browser.authenticate.bind(browser), AuthenticationEnded },
  './clerk-error': clerkError,
  './sealed-file': { readSealed: async () => savedSession, writeSealed: async () => {} },
  './cloud': {
    revokeThisDevice: async (_base: string, token: string, userId: string) => { revoked.push(`${userId} ${token}`) },
    dropDeviceKey: async (userId: string) => { dropped.push(userId) },
  },
  './environment': {
    identity: { appId: 'test.codync', scheme: 'codync', environment: 'dev' },
    buildConfig: { clerkPublishableKey: `pk_test_${Buffer.from('clerk.example.test$').toString('base64')}`, cloudURL: 'https://cloud.example.test' },
  },
}, {
  URL, URLSearchParams, Buffer, process: runtime, fetch: (...args: Parameters<typeof fetch>) => globalThis.fetch(...args),
  setTimeout: (retry: () => void) => { retries.push(retry) },
})
const until = async (check: () => boolean) => {
  for (let i = 0; i < 50 && !check(); i++) await new Promise<void>((done) => setImmediate(done))
  assert.ok(check())
}
/** A sign-in's end as a plain object: the service runs in a sandbox of its own, whose objects strict `deepEqual` tells apart. */
const end = (value: object | null) => value && { ...value }
const response = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status })

test('closing the external browser leaves the app usable; retry and a stale nonce do not consume the current sign-in', async () => {
  opened.length = 0
  const account = newAccount()
  const user = () => account.state.user
  let creates = 0
  const verified: string[] = []
  globalThis.fetch = async (input) => {
    const url = new URL(String(input))
    if (url.pathname.endsWith('/prepare_first_factor')) return response({ response: { id: `login-${creates}`, first_factor_verification: { external_verification_redirect_url: `https://browser.example.test/${creates}` } } })
    if (url.pathname.endsWith('/sign_ins')) return response({ response: { id: `login-${++creates}` } })
    if (url.pathname.includes('/sign_ins/')) {
      verified.push(url.pathname)
      if (url.searchParams.get('rotating_token_nonce') === 'incomplete') return response({ response: { id: `login-${creates}`, status: 'needs_identifier' }, client: { last_active_session_id: 'wrong-session', sessions: [{ id: 'wrong-session', status: 'active', user: { id: 'wrong-user' } }] } })
      if (url.searchParams.get('rotating_token_nonce') === 'stale') return response({ errors: [{ code: 'signed_out', message: 'Signed out' }] }, 401)
      return response({ response: { id: `login-${creates}`, status: 'complete' } })
    }
    return response({ response: { last_active_session_id: 'session', sessions: [{ id: 'session', status: 'active', user: { id: 'user' } }] } })
  }
  const first = account.signIn('apple')
  await until(() => opened.length === 1)
  assert.equal(account.state.busy, false)
  assert.equal(account.state.error, null)
  const second = account.signIn('google')
  await until(() => opened.length === 2)
  assert.deepEqual(end(await first), { reason: 'cancelled' })
  handleURL('test.codync://callback?rotating_token_nonce=stale')
  await until(() => verified.length === 1 && !account.state.busy)
  assert.equal(user(), null)
  assert.equal(account.state.error, null)
  handleURL('test.codync://callback?rotating_token_nonce=incomplete')
  await until(() => verified.length === 2 && !account.state.busy)
  assert.equal(user(), null)
  handleURL('test.codync://callback?rotating_token_nonce=current')
  assert.equal(await second, null)
  assert.equal(user()?.userId, 'user')
  assert.equal(account.state.busy, false)
  assert.deepEqual(verified, Array(3).fill('/v1/client/sign_ins/login-2'))
})

test('browser launch and callback network failures reset loading and allow a retry', async () => {
  const account = newAccount()
  globalThis.fetch = async (input) => {
    const url = new URL(String(input))
    if (url.pathname.endsWith('/sign_ins')) return response({ response: { id: 'login' } })
    if (url.pathname.endsWith('/prepare_first_factor')) return response({ response: { id: 'login', first_factor_verification: { external_verification_redirect_url: 'https://browser.example.test' } } })
    throw new Error('Network unavailable')
  }
  platform.open = async () => { throw new Error('No browser') }
  // What it ran into, never the error's text: neither a fetch nor Clerk said anything.
  assert.deepEqual(end(await account.signIn('google')), { reason: 'error', cause: 'other' })
  assert.equal(account.state.busy, false)
  platform.open = async (url) => { opened.push(url) }
  opened.length = 0
  const retry = account.signIn('apple')
  await until(() => opened.length === 1)
  handleURL('test.codync://callback?rotating_token_nonce=current')
  assert.deepEqual(end(await retry), { reason: 'error', cause: 'other' })
  assert.equal(account.state.busy, false)
  assert.match(account.state.error ?? '', /Couldn't sign in/)
})

test('deleting the account removes the user in Clerk; a failure changes nothing', async () => {
  const account = newAccount()
  let deleted = false
  let reachable = false
  globalThis.fetch = async (input, init) => {
    const url = new URL(String(input))
    if (url.pathname === '/v1/me' && init?.method === 'DELETE') {
      if (!reachable) throw new Error('Network unavailable')
      deleted = true
      return response({ response: { deleted: true }, client: { sessions: [] } })
    }
    return response({ response: deleted ? { sessions: [] } : { last_active_session_id: 'session', sessions: [{ id: 'session', status: 'active', user: { id: 'user' } }] } })
  }
  await (account as unknown as { refreshClient(): Promise<void> }).refreshClient()
  assert.equal(account.state.user?.userId, 'user')
  assert.equal(await account.deleteAccount(), false)
  assert.equal(account.state.user?.userId, 'user', 'still signed in')
  assert.equal(account.state.busy, false)
  assert.deepEqual(dropped, [])
  reachable = true
  assert.equal(await account.deleteAccount(), true)
  assert.equal(account.state.user, null)
  assert.equal(account.state.busy, false)
  assert.deepEqual(dropped, ['user'], "this install's key for the account goes")
  assert.deepEqual(revoked, [], "Clerk's user.deleted revokes it in the cloud")
})

const activeUser = { last_active_session_id: 'session', sessions: [{ id: 'session', status: 'active', user: { id: 'user' } }] }

test('signing out hands the key back only once Clerk signed out, on the token taken before', async () => {
  revoked.length = 0
  dropped.length = 0
  const account = newAccount()
  let signedIn = true
  let reachable = false
  globalThis.fetch = async (input) => {
    const url = new URL(String(input))
    if (url.pathname === '/v1/client/sessions/session/tokens') return signedIn ? response({ jwt: 'jwt' }) : response({}, 404)
    if (url.pathname === '/v1/client/sessions/session/remove') {
      if (!reachable) throw new Error('Network unavailable')
      signedIn = false
      return response({ response: {}, client: { sessions: [] } })
    }
    return response({ response: signedIn ? activeUser : { sessions: [] } })
  }
  await (account as unknown as { refreshClient(): Promise<void> }).refreshClient()
  await account.signOut()
  assert.equal(account.state.user?.userId, 'user', 'still signed in')
  assert.match(account.state.error ?? '', /Couldn't sign out/)
  assert.deepEqual([revoked, dropped], [[], []], 'a sign-out that failed keeps the key')
  reachable = true
  await account.signOut()
  assert.equal(account.state.user, null)
  assert.equal(account.state.busy, false)
  assert.deepEqual(revoked, ['user jwt'])
  assert.deepEqual(dropped, ['user'])
})

test('a saved session stays restoring until Clerk answers; only Clerk turning it down signs out', async () => {
  const answers: (() => Response)[] = [
    () => response({ errors: [{ message: 'busy' }] }, 503),
    () => new Response('<html>Hotel Wi-Fi</html>', { status: 200 }),
    () => { throw new Error('Network unavailable') },
    () => response({ response: activeUser }),
  ]
  globalThis.fetch = async () => answers.shift()!()
  savedSession = 'saved'
  type Restoring = { restore(): Promise<void>; state: InstanceType<typeof AccountService>['state'] }
  const restoring = newAccount() as unknown as Restoring
  const restored = restoring.restore()
  for (let tries = 1; tries <= 3; tries++) {
    await until(() => retries.length === 1)
    assert.equal(restoring.state.ready, false, 'not shown signed out while Clerk can\'t say')
    retries.shift()!()
  }
  await restored
  assert.equal(restoring.state.ready, true)
  assert.equal(restoring.state.user?.userId, 'user')
  assert.deepEqual(issues, ['restore_service', 'restore_network', 'restore_other'])

  globalThis.fetch = async () => response({ errors: [{ message: 'Signed out' }] }, 401)
  const declined = newAccount() as unknown as Restoring
  await declined.restore()
  assert.deepEqual([declined.state.ready, declined.state.user], [true, null])
  assert.equal(issues.at(-1), 'restore_rejected')
  savedSession = null
})

test('a sign-in Clerk turns down, or cannot be reached for, says which', async () => {
  const account = newAccount()
  globalThis.fetch = async () => response({ errors: [{ code: 'oauth_access_denied', message: 'Denied' }] }, 422)
  assert.deepEqual(end(await account.signIn('github')), { reason: 'error', cause: 'refused' })
  globalThis.fetch = async () => { throw new TypeError('fetch failed') }
  assert.deepEqual(end(await account.signIn('github')), { reason: 'error', cause: 'network' })
  globalThis.fetch = async () => new Response('<html>captive portal</html>', { status: 200 })
  assert.deepEqual(end(await account.signIn('github')), { reason: 'error', cause: 'network' })
})

test('restoration reports fixed categories once per reason and ignores a first launch', async () => {
  const restore = () => (newAccount() as unknown as { restore(): Promise<void> }).restore()
  await restore()
  assert.deepEqual(issues, [])
  savedSession = 'private token'
  let attempts = 0
  globalThis.fetch = async () => {
    if (++attempts <= 2) throw new TypeError('https://private.example.test/?token=secret')
    return response({ response: { sessions: [] } })
  }
  const done = restore()
  for (let retry = 0; retry < 2; retry++) {
    await until(() => retries.length === 1)
    retries.shift()!()
  }
  await done
  savedSession = null
  assert.deepEqual(issues, ['restore_network', 'restore_inactive'])
})

test('a packaged Mac sign-in reports a different callback handler without stopping the browser flow', async () => {
  opened.length = 0
  runtime.platform = 'darwin'
  try {
    globalThis.fetch = async () => response({ response: { id: 'test', first_factor_verification: { external_verification_redirect_url: 'https://browser.example.test/' },
        status: 'complete', ...activeUser } })
    const done = newAccount().signIn('google')
    await until(() => opened.length === 1)
    handleURL('test.codync://callback?rotating_token_nonce=private')
    assert.equal(await done, null)
    assert.deepEqual(issues, ['callback_not_default'])
  } finally {
    runtime.platform = 'win32'
  }
})
