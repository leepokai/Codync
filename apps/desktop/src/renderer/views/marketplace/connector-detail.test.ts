import assert from 'node:assert/strict'
import { test } from 'node:test'
import { complete, connectAction, connectBlocked, connectorStatus, firstRunnable, installedFor, needsSetup, statusEvent, tapStep } from './connector-detail.ts'
import type { InstallOption, InstalledConnector, MarketConnector } from './market-models.ts'

const option = (id: string, extra: Partial<InstallOption> = {}): InstallOption => ({ id, kind: 'npm', label: id, inputs: [], ...extra })
const item = (options: InstallOption[]): MarketConnector => ({ name: 'io.example/server', title: 'Example', options })
const installed = (auth: string | null = null): InstalledConnector => ({ id: 'c1', name: 'Example', description: '', registryName: 'io.example/server', kind: 'remote', keys: [], auth })

test('the sheet starts on a way to run this computer can run', () => {
  assert.equal(firstRunnable(item([option('oci', { missing: 'docker' }), option('npm')])), 'npm')
  assert.equal(firstRunnable(item([option('oci', { missing: 'docker' })])), 'oci')
  assert.equal(firstRunnable(item([])), '')
})

test('the card reads what is installed, never what a check would find', () => {
  assert.deepEqual(connectorStatus(installed(), option('npm')), { kind: 'connected' })
  assert.deepEqual(connectorStatus(installed('signedOut'), option('npm')), { kind: 'needsSignIn' })
  assert.deepEqual(connectorStatus(null, option('oci', { missing: 'docker' })), { kind: 'needsRuntime', runtime: 'docker' })
  assert.deepEqual(connectorStatus(null, option('npm')), { kind: 'notConnected' })
  assert.equal(statusEvent({ kind: 'needsRuntime', runtime: 'docker' }), 'needs_runtime')
})

test('after a failed Connect, a connector it saved is not called Connected', () => {
  assert.deepEqual(connectorStatus(installed(), option('npm'), true), { kind: 'notConnected' })
  assert.deepEqual(connectorStatus(installed('signedOut'), option('npm'), true), { kind: 'needsSignIn' })
})

test('Connect shows the setup first only when there is a choice or keys to fill in', () => {
  const key = { name: 'KEY', secret: true, required: true }
  assert.equal(needsSetup(item([option('npm')]), option('npm')), false)
  assert.equal(needsSetup(item([option('npm'), option('remote')]), option('npm')), true)
  assert.equal(needsSetup(item([option('npm', { inputs: [key] })]), option('npm', { inputs: [key] })), true)
})

test('only the catalog entry it was installed from counts as installed', () => {
  assert.equal(installedFor(item([]), [installed()])?.id, 'c1')
  assert.equal(installedFor(item([]), [{ ...installed(), registryName: 'io.other/server' }]), null)
})

test('a Connect tap sets up, installs, or finishes the saved connector', () => {
  const key = { name: 'KEY', secret: true, required: true }
  const keyed = option('npm', { inputs: [key] })
  assert.deepEqual(connectAction(item([keyed]), null, keyed, false, false), { kind: 'setUp' })
  assert.deepEqual(connectAction(item([keyed]), null, keyed, true, false), { kind: 'install', option: keyed })
  assert.deepEqual(connectAction(item([option('npm')]), null, option('npm'), false, false), { kind: 'install', option: option('npm') })
  assert.deepEqual(connectAction(item([keyed]), installed(), keyed, false, false), { kind: 'settle', connector: installed() })
  // A failed try that installed it installs again, so typed keys replace the saved ones.
  assert.deepEqual(connectAction(item([keyed]), installed(), keyed, true, true), { kind: 'install', option: keyed })
  // One installed before the page opened only settles again after a failed try, whatever way the page shows.
  assert.deepEqual(connectAction(item([keyed, option('remote')]), installed(), keyed, true, false), { kind: 'settle', connector: installed() })
  assert.equal(connectAction(item([]), null, undefined, false, false), null)
  assert.equal(tapStep({ kind: 'setUp' }), 'setup')
  assert.equal(tapStep({ kind: 'settle', connector: installed('signedOut') }), 'sign_in')
  assert.equal(tapStep({ kind: 'settle', connector: installed() }), 'install')
})

test('Connect signs in again once the server refused the sign-in the connector holds', () => {
  const step = (connector: InstalledConnector) => tapStep({ kind: 'settle', connector })
  assert.equal(step({ ...installed('signedIn'), needsReconnect: true }), 'sign_in')
  assert.equal(step({ ...installed('signedIn'), needsReconnect: false }), 'install')
  assert.equal(step({ ...installed('none'), needsReconnect: true }), 'install', 'a refused key has no sign-in page')
  assert.equal(step(installed('signedIn')), 'install', 'a host without needsReconnect says nothing of a refusal')
})

test('Connect waits for required keys, except to retry a saved connector', () => {
  const keyed = option('npm', { inputs: [{ name: 'KEY', secret: true, required: true }, { name: 'URL', secret: false, required: true, default: 'x' }] })
  const notConnected = { kind: 'notConnected' } as const
  assert.equal(complete(keyed, {}), false)
  assert.equal(complete(keyed, { KEY: 'k' }), true)
  assert.equal(complete(undefined, {}), false)
  assert.equal(connectBlocked(notConnected, keyed, {}, true, null), true)
  assert.equal(connectBlocked(notConnected, keyed, {}, false, null), false)
  assert.equal(connectBlocked(notConnected, keyed, {}, true, installed()), false)
  assert.equal(connectBlocked(notConnected, keyed, { KEY: '', URL: 'y' }, true, installed()), true)
  assert.equal(connectBlocked({ kind: 'needsRuntime', runtime: 'docker' }, keyed, { KEY: 'k' }, true, null), true)
})
