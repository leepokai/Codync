import assert from 'node:assert/strict'
import { test } from 'node:test'
import { changedToNotice, isLive, parseAgentSetups, runToOpen, setupFor, setupStatus, type AgentSetup } from './agent-setups.ts'
import { installPhase, installTexts, isLivePhase } from './install-phase.ts'

const run = (term: string, state: AgentSetup['state'], backend = 'dsh', step: AgentSetup['step'] = 'install'): AgentSetup =>
  ({ backend, step, term, command: 'npm install -g x', state, code: state === 'failed' ? 1 : state === 'done' ? 0 : null, elapsed: 3 })

test('setups from the host are read, and what this app can not read is left out', () => {
  const setups = parseAgentSetups([run('a', 'running'), { term: 'b', backend: 'x', step: 'login', state: 'running' }, { term: 'c', backend: 'x', step: 'install', state: 'later' }, null])
  assert.deepEqual(setups.map((s) => s.term), ['a'])
  assert.deepEqual(parseAgentSetups(undefined), [])
})

test('the latest run of a step is the one shown; Node.js belongs to the computer', () => {
  const setups = [run('old', 'failed'), run('new', 'running'), run('node', 'running', '', 'node')]
  assert.equal(setupFor(setups, 'dsh', 'install')?.term, 'new')
  assert.equal(setupFor(setups, 'claude', 'node')?.term, 'node')
  assert.equal(setupFor(setups, 'claude', 'install'), null)
  assert.ok(isLive(run('x', 'needsInput')) && !isLive(run('x', 'done')) && !isLive(null))
})

test('a notice comes once a run ends or asks something, not again for the same state', () => {
  const before = [run('a', 'running'), run('b', 'running', 'other')]
  const after = [run('a', 'done'), run('b', 'needsInput', 'other')]
  assert.deepEqual(changedToNotice(before, after).map((s) => [s.term, s.state]), [['a', 'done'], ['b', 'needsInput']])
  assert.deepEqual(changedToNotice(after, after), [])
  assert.deepEqual(changedToNotice([], [run('c', 'running')]), [])
})

test('the sheet says preparing, installing, needs your input, installed or could not install', () => {
  const phase = (o: Partial<Parameters<typeof installPhase>[0]>) => installPhase({ error: null, exitCode: null, state: null, printed: false, ...o })
  assert.equal(phase({}), 'preparing')
  assert.equal(phase({ state: 'running', printed: true }), 'installing')
  assert.equal(phase({ state: 'needsInput', printed: true }), 'needsInput')
  assert.equal(phase({ exitCode: 0 }), 'done')
  assert.equal(phase({ exitCode: 1, state: 'running' }), 'failed', 'the terminal knows it ended before the host says so')
  assert.equal(phase({ error: 'that terminal is gone' }), 'failed')
  assert.equal(installTexts('failed', { code: 3 }).detail, 'It stopped with error {code}. The log is in Details.')
  assert.equal(installTexts('failed', { code: null, error: 'gone' }).raw, 'gone')
})

test('a row says how a run stands while it goes or after it failed, and the sheet opens on no finished run', () => {
  assert.equal(setupStatus(run('a', 'running')), 'Installing…')
  assert.equal(setupStatus(run('a', 'needsInput')), 'Needs your input')
  assert.equal(setupStatus(run('a', 'failed')), "Couldn't install")
  assert.equal(setupStatus(run('a', 'done')), null)
  assert.equal(setupStatus(null), null)
  assert.equal(runToOpen(run('a', 'running'))?.term, 'a')
  assert.equal(runToOpen(run('a', 'failed'))?.term, 'a')
  assert.equal(runToOpen(run('a', 'done')), null, 'a finished run makes way for a new one')
  assert.ok(isLivePhase('preparing') && isLivePhase('needsInput') && !isLivePhase('failed') && !isLivePhase('done'))
})
