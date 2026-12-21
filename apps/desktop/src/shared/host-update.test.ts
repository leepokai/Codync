import assert from 'node:assert/strict'
import test from 'node:test'
import { hostUpdateFixture } from './test-support/host-update.ts'
import { settle } from './test-support/main-module.ts'

for (const platform of ['darwin', 'win32']) {
  test(`${platform}: updating stops the bundled host after unregistering screen and persists restart`, async () => {
    const f = hostUpdateFixture({ platform })
    ;(f.host as unknown as { local: object | null }).local = { url: 'http://127.0.0.1:7777' }
    await f.host.prepareForUpdate()
    await settle()
    assert.equal(f.host.local, null, 'a stopped host is no longer attached, so events wait for it to answer again')
    assert.deepEqual(f.order, ['unregisterScreen', 'stop'])
    assert.equal(f.persisted.hostRestartAfterAppUpdate, true)
    await f.host.refresh()
    assert.deepEqual(f.calls, [['stop']], 'refresh cannot restart the host during replacement')
    assert.equal(await f.host.isIdleForUpdate(), false)
  })
}

for (const options of [{ platform: 'linux' }, { devPort: '19333' }]) {
  test(`app replacement leaves externally managed hosts running: ${JSON.stringify(options)}`, async () => {
    const f = hostUpdateFixture(options)
    await f.host.prepareForUpdate()
    assert.equal(f.calls.length, 0)
    assert.equal(f.order.length, 0)
    assert.equal(f.prefs.get('hostRestartAfterAppUpdate'), false)
  })
}

test('an install already in progress prevents update preparation from stopping the host', async () => {
  const f = hostUpdateFixture()
  const installing = f.host.install()
  await settle()
  await assert.rejects(f.host.prepareForUpdate(), /being installed/)
  assert.equal(f.calls.some((args) => args[0] === 'stop'), false)
  await f.tick(1000)
  await installing
})

test('missing bundled binary rejects preparation without pretending stop succeeded', async () => {
  const f = hostUpdateFixture({ missingBinary: true })
  await assert.rejects(f.host.prepareForUpdate(), /bundled host is missing/)
  assert.equal(f.calls.length, 0)
})

test('failed stop reports the error and cancellation reinstalls the service once', async () => {
  const f = hostUpdateFixture()
  f.behavior.stopStatus = 1
  await assert.rejects(f.host.prepareForUpdate(), /service command failed/)
  f.host.resumeAfterCancelledUpdate()
  f.host.resumeAfterCancelledUpdate()
  await settle()
  assert.deepEqual(f.calls, [['stop'], ['install', '--port', '19222']])
  await f.tick(1000)
})

test('new app launch reinstalls the host and clears restart marker only after health matches', async () => {
  const f = hostUpdateFixture({ restartMarker: true })
  const starting = f.host.refresh()
  await settle()
  assert.deepEqual(f.calls, [['install', '--port', '19222']])
  assert.equal(f.prefs.get('hostRestartAfterAppUpdate'), true)
  f.behavior.reachable = false
  await f.tick(1000)
  await starting
  assert.equal(f.prefs.get('hostRestartAfterAppUpdate'), true)
  f.behavior.reachable = true
  await f.tick(5000)
  assert.equal(f.host.state.kind, 'running')
  assert.equal(f.host.local?.computerId, 'fixture-computer')
  assert.equal(f.prefs.get('hostRestartAfterAppUpdate'), false)
})

test('a stale host binary cannot satisfy the restart marker', async () => {
  const f = hostUpdateFixture({ restartMarker: true })
  f.behavior.wrongBinary = true
  const starting = f.host.refresh()
  await settle()
  await f.tick(1000)
  await starting
  assert.equal(f.prefs.get('hostRestartAfterAppUpdate'), true)
  assert.notEqual(f.host.state.kind, 'running')
})

test('failed service installation keeps the restart marker and exposes the error', async () => {
  const f = hostUpdateFixture({ restartMarker: true })
  f.behavior.installStatus = 1
  await f.host.refresh()
  assert.equal(f.prefs.get('hostRestartAfterAppUpdate'), true)
  assert.equal(f.host.state.kind, 'failed')
  if (f.host.state.kind === 'failed') assert.match(f.host.state.message, /service command failed/)
})

test('an uninstalled host does not acquire a restart marker', async () => {
  const f = hostUpdateFixture({ installed: false })
  await f.host.prepareForUpdate()
  assert.equal(f.prefs.get('hostRestartAfterAppUpdate'), false)
})

test('win32: a running host whose Run entry was dropped is not installed again', async () => {
  const f = hostUpdateFixture({ platform: 'win32', installed: false })
  await f.host.refresh()
  assert.deepEqual(f.calls, [], 'reinstalling would stop the running host')
  f.behavior.reachable = false
  const installing = f.host.refresh()
  await settle()
  assert.deepEqual(f.calls, [['install', '--port', '19222']])
  await f.tick(1000)
  await installing
})

test('idle detection distinguishes working, offline and idle hosts', async () => {
  const f = hostUpdateFixture()
  assert.equal(await f.host.isIdleForUpdate(), true)
  f.behavior.busy = true
  assert.equal(await f.host.isIdleForUpdate(), false)
  f.behavior.reachable = false
  assert.equal(await f.host.isIdleForUpdate(), false)
})

test('win32: a working host whose Run entry was dropped holds the update', async () => {
  const f = hostUpdateFixture({ platform: 'win32', installed: false })
  f.behavior.busy = true
  assert.equal(await f.host.isIdleForUpdate(), false)
  f.behavior.busy = false
  assert.equal(await f.host.isIdleForUpdate(), true)
  f.behavior.reachable = false
  assert.equal(await f.host.isIdleForUpdate(), true, 'no service and no host: nothing to interrupt')
})


test('an update another device asks for reaches the updater once per request', async () => {
  const f = hostUpdateFixture()
  let requests = 0
  f.host.on('updateRequested', () => requests++)
  const installing = f.host.install()
  await settle()
  await f.tick(1000)
  await installing
  assert.equal(requests, 0)
  f.behavior.updateRequested = 1_000
  await f.tick(5000)
  await f.tick(5000)
  assert.equal(requests, 1, 'a request the poll sees again is passed on once')
  f.behavior.updateRequested = 2_000
  await f.tick(5000)
  assert.equal(requests, 2)
  assert.ok(f.fetched.length > 0 && f.fetched.every((url) => url.endsWith('/health?app=true')), 'the poll tells the host this app is open')
})

test('development install and stop reject a production binary before touching its service', async () => {
  const f = hostUpdateFixture({ environment: 'dev' })
  f.behavior.binaryEnvironment = 'main'
  await f.host.install()
  assert.equal(f.host.state.kind, 'failed')
  assert.deepEqual(f.calls, [])
  assert.equal(await f.host.uninstall(), false)
  assert.deepEqual(f.calls, [])
})

test('development service installs on its own port', async () => {
  const f = hostUpdateFixture({ environment: 'dev' })
  const installing = f.host.install()
  await settle()
  assert.deepEqual(f.calls, [['install', '--port', '19223']])
  await f.tick(1000)
  await installing
  assert.equal(f.host.state.kind, 'running')
})

type Behavior = ReturnType<typeof hostUpdateFixture>['behavior']

/** A host that starts with the given behavior, checked `checks` times five seconds apart, and the failures it reported. */
async function checked(set: (b: Behavior) => void, checks = 7) {
  const f = hostUpdateFixture()
  const failures: unknown[] = []
  f.host.on('setupFailed', (failure) => failures.push(failure))
  set(f.behavior)
  await f.host.refresh()
  await settle()
  for (let i = 0; i < checks; i++) {
    await f.tick(1000)
    await f.tick(5000)
  }
  // Every check past the fifth says so again; analytics sends each once.
  return { f, failures: [...new Set(failures.map((failure) => JSON.stringify(failure)))].map((failure) => JSON.parse(failure) as unknown) }
}

for (const [reason, set] of [
  ['no_answer', (b) => { b.reachable = false }],
  ['port_taken', (b) => { b.portTaken = true }],
  ['token_unreadable', (b) => { b.tokenReadable = false }],
  ['hash_unreadable', (b) => { b.binaryReadable = false }],
] as const satisfies readonly (readonly [string, (b: Behavior) => void])[]) {
  test(`a host that can't be used reports why after six checks: ${reason}`, async () => {
    const { f, failures } = await checked(set)
    assert.deepEqual(failures, [{ stage: 'not_responding', reason }])
    assert.equal(f.host.state.kind, 'failed')
    assert.deepEqual(f.calls, [], 'only another build is replaced')
  })
}

test('another build of the host is replaced right away, without waiting for Try again', async () => {
  const { f, failures } = await checked((b) => { b.wrongBinary = true }, 1)
  assert.deepEqual(f.calls, [['install', '--port', '19222']])
  f.behavior.wrongBinary = false
  await f.tick(1000)
  await f.tick(5000)
  assert.equal(f.host.state.kind, 'running')
  assert.deepEqual(failures, [])
})

test('another build that comes back after the host worked is replaced again', async () => {
  const { f } = await checked((b) => { b.wrongBinary = true }, 1)
  f.behavior.wrongBinary = false
  await f.tick(1000)
  await f.tick(5000)
  assert.equal(f.host.state.kind, 'running')
  f.behavior.wrongBinary = true
  await f.tick(5000)
  await settle()
  assert.deepEqual(f.calls, [['install', '--port', '19222'], ['install', '--port', '19222']])
})

test('another build that survives its replacement is reported as other_build, once replaced', async () => {
  const { f, failures } = await checked((b) => { b.wrongBinary = true }, 8)
  assert.deepEqual(f.calls, [['install', '--port', '19222']], 'one install per build, not one every check')
  assert.deepEqual(failures, [{ stage: 'not_responding', reason: 'other_build', mismatch: 'hash' }])
  if (f.host.state.kind === 'failed') assert.match(f.host.state.message, /\/bundle\/codync-host/)
})

test("another build is still replaced once this app's host, unreadable at first, can be read", async () => {
  const { f } = await checked((b) => { b.wrongBinary = true; b.binaryReadable = false }, 1)
  assert.deepEqual(f.calls, [])
  f.behavior.binaryReadable = true
  await f.tick(5000)
  await settle()
  assert.deepEqual(f.calls, [['install', '--port', '19222']])
})

test("another build is replaced even when this app's host can't be read again just then", async () => {
  const { f } = await checked(() => {}, 1)
  assert.equal(f.host.state.kind, 'running')
  f.behavior.wrongBinary = true
  f.behavior.binaryReadable = false
  await f.tick(5000)
  await settle()
  assert.deepEqual(f.calls, [['install', '--port', '19222']])
})

for (const platform of ['darwin', 'win32']) {
  test(`${platform}: the host starts at login only when the app opens at login`, async () => {
    const f = hostUpdateFixture({ platform })
    await f.host.refresh()
    await settle()
    assert.deepEqual(f.logins, ['off'], 'Open at login is off by default: nothing starts at login')
    f.behavior.launchAtLogin = true
    await f.host.syncLoginStart()
    assert.deepEqual(f.logins, ['off', 'on'])
  })
}

test('a host the app does not own keeps its own start at login', async () => {
  for (const options of [{ platform: 'linux' }, { devPort: '19333' }, { installed: false }]) {
    const f = hostUpdateFixture(options)
    await f.host.syncLoginStart()
    assert.deepEqual(f.logins, [], JSON.stringify(options))
  }
})

test('a start at login that cannot be set is reported', async () => {
  const f = hostUpdateFixture()
  f.behavior.loginStatus = 1
  const failed: boolean[] = []
  f.host.on('loginStartFailed', (on) => failed.push(on))
  await f.host.syncLoginStart()
  assert.deepEqual(failed, [false])
})

test('after a full Quit stops the host, nothing starts it again before the app quits', async () => {
  const f = hostUpdateFixture()
  assert.equal(await f.host.quit(), true)
  f.behavior.installed = false
  await f.host.refresh()
  await f.host.install()
  assert.deepEqual(f.calls, [['quit']])
})

for (const platform of ['darwin', 'win32']) {
  test(`${platform}: opening the app after login starts an installed but inactive host`, async () => {
    const f = hostUpdateFixture({ platform })
    f.behavior.reachable = false
    f.host.start()
    await settle()
    assert.deepEqual(f.calls, [['install', '--port', '19222']])
    f.behavior.reachable = true
    await f.tick(1000)
    await settle()
    assert.equal(f.host.state.kind, 'running')
    assert.deepEqual(f.logins, ['off'])
  })
}

test('a staged update that cancels Quit can reinstall the removed service', async () => {
  const f = hostUpdateFixture()
  await f.host.quit()
  f.behavior.installed = false
  await f.host.prepareForUpdate()
  f.host.resumeAfterCancelledUpdate()
  await settle()
  assert.deepEqual(f.calls.at(-1), ['install', '--port', '19222'])
  await f.tick(1000)
  assert.equal(f.host.state.kind, 'running')
})
