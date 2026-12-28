import assert from 'node:assert/strict'
import { test } from 'node:test'
import { buildKey, healthProbe, hostProblem, pendingFailure, recoveredProperties, slowInstallSeconds, type HostFacts } from './host-setup.ts'

const own = { hash: 'abc', path: '/Applications/Codync.app/Contents/Resources/codync-host' }
const host = { computerId: 'c1', environment: 'main', binaryHash: own.hash, binaryPath: own.path }
const facts = (over: Partial<HostFacts> = {}): HostFacts => ({
  probe: healthProbe(200, host),
  environment: 'main',
  port: 19222,
  token: 't',
  tokenPath: '/home/u/.codync/token',
  own,
  windows: false,
  ...over,
})

test('a host that is this app’s, with a readable token, has no problem', () => {
  assert.equal(hostProblem(facts()), null)
})

test('nothing answering on the port is no_answer', () => {
  assert.deepEqual(pick(hostProblem(facts({ probe: healthProbe(null, null) }))), { stage: 'not_responding', reason: 'no_answer' })
})

test('another program answering on the port is port_taken, not no_answer', () => {
  assert.equal(hostProblem(facts({ probe: healthProbe(404, null) }))?.reason, 'port_taken')
  assert.equal(hostProblem(facts({ probe: healthProbe(200, { status: 'ok' }) }))?.reason, 'port_taken', 'an answer without a computer id')
})

test('a host still starting is starting, not no_answer or port_taken', () => {
  const probe = healthProbe(503, { starting: true })
  assert.deepEqual(probe, { kind: 'starting' })
  assert.deepEqual(pick(hostProblem(facts({ probe }))), { stage: 'not_responding', reason: 'starting' })
  assert.equal(healthProbe(503, { starting: false }).kind, 'notHost', 'only the host’s own starting answer counts')
})

test('an unreadable token is token_unreadable', () => {
  assert.deepEqual(pick(hostProblem(facts({ token: null }))), { stage: 'not_responding', reason: 'token_unreadable' })
})

test('this app’s own host binary unreadable is hash_unreadable', () => {
  assert.deepEqual(pick(hostProblem(facts({ own: { ...own, hash: null } }))), { stage: 'not_responding', reason: 'hash_unreadable' })
})

test('another build of the host is other_build, saying whether its contents or path differ', () => {
  const other = (h: object) => hostProblem(facts({ probe: healthProbe(200, { ...host, ...h }) }))
  assert.deepEqual(pick(other({ binaryHash: 'old' })), { stage: 'not_responding', reason: 'other_build', mismatch: 'hash' })
  assert.equal(other({ binaryPath: '/opt/homebrew/bin/codync-host' })?.mismatch, 'path')
  assert.equal(other({ binaryHash: 'old', binaryPath: '/x' })?.mismatch, 'both')
  assert.match(other({ binaryPath: '/opt/homebrew/bin/codync-host' })?.message ?? '', /\/opt\/homebrew\/bin\/codync-host/, 'the window names the running one')
})

test('Windows compares the host’s path without case', () => {
  const win = { hash: 'abc', path: 'C:\\Users\\a\\AppData\\Local\\Programs\\Codync\\resources\\codync-host.exe' }
  const probe = healthProbe(200, { ...host, binaryPath: win.path.toUpperCase() })
  assert.equal(hostProblem(facts({ probe, own: win, windows: true })), null)
  assert.equal(hostProblem(facts({ probe, own: win, windows: false }))?.reason, 'other_build')
})

test('another environment’s host is its own stage, before the token or build checks', () => {
  const probe = healthProbe(200, { ...host, environment: 'dev' })
  assert.equal(hostProblem(facts({ probe, token: null }))?.stage, 'environment')
})

test('a manually started development host skips the build check', () => {
  assert.equal(hostProblem(facts({ probe: healthProbe(200, { ...host, binaryHash: 'old' }), own: null })), null)
})

test('two builds have different keys, and one build keeps its key', () => {
  assert.notEqual(buildKey({ binaryHash: 'a', binaryPath: '/x' }), buildKey({ binaryHash: 'b', binaryPath: '/x' }))
  assert.equal(buildKey({ binaryHash: 'a', binaryPath: '/x' }), buildKey({ binaryHash: 'a', binaryPath: '/x', computerId: 'c' }))
})

const pick = (p: ReturnType<typeof hostProblem>) =>
  p && Object.fromEntries(Object.entries({ stage: p.stage, reason: p.reason, mismatch: p.mismatch }).filter(([, v]) => v !== undefined))

test('a saved pending failure is read back, and anything else is ignored', () => {
  const saved = { stage: 'not_responding', reason: 'no_answer', distinctId: 'h1', at: 1, launch: 'l1' }
  assert.deepEqual(pendingFailure(saved), saved)
  assert.equal(pendingFailure(undefined), null)
  assert.equal(pendingFailure({ stage: 'install' }), null)
})

test('a recovery says what it recovered from, whether the app was opened again, and after how long', () => {
  const pending = { stage: 'not_responding' as const, reason: 'other_build' as const, distinctId: 'h1', at: 0, launch: 'l1' }
  assert.deepEqual(recoveredProperties(pending, 'l1', 90_000), { stage: 'not_responding', reason: 'other_build', relaunched: false, minutes: 2 })
  assert.equal(recoveredProperties(pending, 'l2', 0).relaunched, true)
  assert.equal('reason' in recoveredProperties({ ...pending, stage: 'install', reason: undefined }, 'l1', 0), false)
})

test('an install that took a minute or more is slow, in whole seconds; a quicker one is not', () => {
  assert.equal(slowInstallSeconds(1_200), null)
  assert.equal(slowInstallSeconds(59_999), null)
  assert.equal(slowInstallSeconds(60_000), 60)
  // The Windows service kept the app waiting out its 2-minute limit (#1275).
  assert.equal(slowInstallSeconds(120_400), 120)
})
