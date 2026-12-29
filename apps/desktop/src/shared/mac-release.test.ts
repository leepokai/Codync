import test from 'node:test'
import assert from 'node:assert/strict'
import { compareMacBuilds, isMacBuild, readMacRelease } from './mac-release.ts'
import { appHeader } from './compat.ts'

test('CI attempts order numerically without changing the Host compatibility version', () => {
  const v = '2.67.0-dev.101.10'
  assert.equal(isMacBuild(v), true)
  assert.equal(appHeader(v), appHeader('2.67.0'))
  for (const bad of ['2.67.0', '2.67.0-dev.01.2', '../' + v, v + '/other', v + '+main']) assert.equal(isMacBuild(bad), false)
  for (const old of ['2.67.0-dev.101.9', '2.67.0-dev.99.12', '2.66.99-dev.110.1']) assert.ok(compareMacBuilds(v, old) > 0)
})

test('a forged release cannot redirect the updater', async () => {
  const payload = JSON.stringify({ channel: 'codync-dev-macos', version: '2.67.0-dev.101.1' })
  await assert.rejects(readMacRelease(JSON.stringify({ payload, signature: btoa('x'.repeat(64)) })), /signature/)
})
