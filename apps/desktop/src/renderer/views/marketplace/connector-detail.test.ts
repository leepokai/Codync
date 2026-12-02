import assert from 'node:assert/strict'
import { test } from 'node:test'
import { connectorStatus, firstRunnable, installedFor, needsSetup, statusEvent } from './connector-detail.ts'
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
