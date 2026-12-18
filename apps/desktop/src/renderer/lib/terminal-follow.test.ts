import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { HostClient } from '../client/host-client'
import { followTerminal, ReconnectBudget, startFailure, terminalStream } from './terminal-follow.ts'

type Run = 'end' | 'fail' | 'gone' | { exit: number } | { outputThenFail: number }

/** A terminal whose subscriptions go as `runs` says, in order; past them, each stays open and quiet. */
function scripted(runs: Run[], options: { reachable?: () => boolean; budget?: ReconnectBudget } = {}) {
  let clock = 0
  const seen = { subscriptions: 0, attaches: 0, output: [] as string[], exits: [] as number[] }
  const follow = followTerminal({
    stream: (onLine, onEnd) => {
      seen.subscriptions++
      const run = runs.shift()
      if (run === undefined) return () => {}
      queueMicrotask(() => {
        if (run === 'end') onEnd(null)
        else if (run === 'fail') onEnd({ status: 0, message: "Can't reach your computer." })
        else if (run === 'gone') onEnd({ status: 404, message: 'No such terminal.' })
        else if ('exit' in run) {
          onLine(JSON.stringify({ type: 'exit', code: run.exit }))
          onEnd(null)
        } else {
          onLine(JSON.stringify({ type: 'output', data: 'aGk=' }))
          clock += run.outputThenFail
          onEnd({ status: 0, message: 'Dropped.' })
        }
      })
      return () => {}
    },
    reachable: options.reachable ?? (() => true),
    onAttach: () => seen.attaches++,
    onOutput: (data) => seen.output.push(data),
    onExit: (code) => seen.exits.push(code),
    retryMs: 1,
    budget: options.budget,
    now: () => clock,
  })
  return { follow, seen }
}

test('six stream ends with no exit code do not give up', async () => {
  const { follow, seen } = scripted([...Array<Run>(6).fill('end'), { exit: 0 }])
  assert.deepEqual(await follow.done, { kind: 'exited', code: 0 })
  assert.equal(seen.subscriptions, 7)
  assert.equal(seen.attaches, 7)
})

test('six quick failures while reachable, the old limit, do not give up', async () => {
  const { follow } = scripted([...Array<Run>(6).fill('fail'), { exit: 1 }])
  assert.deepEqual(await follow.done, { kind: 'exited', code: 1 })
})

test('it gives up only once failing while reachable has taken its budget', async () => {
  let failures = 0
  // Each quick failure counts as its 1 ms wait: a 30 ms budget stands for the real 30 s of 1 s waits.
  const { follow } = scripted(Array<Run>(1_000).fill('fail'), { reachable: () => ++failures > 60, budget: new ReconnectBudget(30, 5) })
  const end = await follow.done
  assert.equal(end.kind, 'gaveUp')
  // Sixty failures away counted for nothing; thirty reachable ones gave up.
  assert.equal(failures, 90)
})

test('a stream open longer than the budget drops once without giving up', async () => {
  const { follow, seen } = scripted([{ outputThenFail: 120_000 }, { exit: 0 }])
  assert.deepEqual(await follow.done, { kind: 'exited', code: 0 })
  assert.deepEqual(seen.output, ['aGk='])
})

test('a terminal the computer no longer has ends at once', async () => {
  const { follow, seen } = scripted(['gone'])
  assert.deepEqual(await follow.done, { kind: 'gone', message: 'No such terminal.' })
  assert.equal(seen.subscriptions, 1)
})

test('stop ends it even while a stream stays open', async () => {
  const { follow } = scripted([])
  await new Promise((resolve) => setTimeout(resolve, 5))
  follow.stop()
  assert.deepEqual(await follow.done, { kind: 'cancelled' })
})

test('one attempt counts for five seconds at most', () => {
  const budget = new ReconnectBudget()
  for (let i = 0; i < 5; i++) assert.equal(budget.failed(120_000, true), false)
  assert.equal(budget.failed(120_000, true), true)
  budget.reset()
  for (let i = 0; i < 60; i++) assert.equal(budget.failed(1_000, false), false)
})

test('a failed start says whether the computer refused, is too old or never answered', () => {
  assert.equal(startFailure(new Error('boom')), 'start')
  assert.equal(startFailure({ status: 0, message: "Can't reach your computer." }), 'start')
  assert.equal(startFailure({ status: 404, message: 'unknown method' }), 'outdated_host')
  assert.equal(startFailure({ status: 400, message: '`step` is install or login: unknown variant `node`' }), 'outdated_host')
  assert.equal(startFailure({ status: 426, message: 'Update', versionRefusal: { version: null, minApp: null } }), 'outdated_host')
  assert.equal(startFailure({ status: 426, message: 'Update', versionRefusal: { version: '2.70.0', minApp: '2.70.0' } }), 'refused')
  assert.equal(startFailure({ status: 400, message: 'Claude Code is not installed' }), 'refused')
})

test('each attempt dials the client the computer has then, not the one it opened on', async () => {
  const dialed: string[] = []
  const client = (name: string) =>
    ({ transport: { stream: (path: string, _onLine: unknown, onEnd: (e: { status: number; message: string } | null) => void) => {
      dialed.push(`${name} ${path}`)
      if (name === 'old') queueMicrotask(() => onEnd({ status: 0, message: 'Tunnel closed.' }))
      return () => {}
    } } }) as unknown as HostClient
  let current: HostClient | null = client('old')
  const offline = { status: 0, message: 'Offline.' }
  const stream = terminalStream(() => current, 't 1', () => offline)
  const follow = followTerminal({ stream, reachable: () => true, onAttach: () => {}, onOutput: () => {}, onExit: () => {}, retryMs: 1 })
  await new Promise((resolve) => setTimeout(resolve, 5))
  current = null
  await new Promise((resolve) => setTimeout(resolve, 5))
  current = client('new')
  await new Promise((resolve) => setTimeout(resolve, 10))
  follow.stop()
  assert.equal(dialed[0], 'old /term/t%201')
  assert.equal(dialed.at(-1), 'new /term/t%201')
  assert.equal(dialed.filter((d) => d.startsWith('new')).length, 1)
})
