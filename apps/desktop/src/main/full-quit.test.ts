import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { AnalyticsEvent } from '../shared/analytics'
import { FullQuit } from './full-quit.ts'

function setup({ ownsService = true, confirmed = true, stops = true } = {}) {
  const steps: string[] = []
  const tracked: AnalyticsEvent[] = []
  const quit = new FullQuit({
    host: {
      ownsService,
      local: {},
      quit: async () => {
        steps.push('stop host')
        return stops
      },
    },
    confirm: async () => {
      steps.push('ask')
      return confirmed
    },
    track: async (event) => {
      tracked.push(event)
    },
    quit: () => steps.push('quit app'),
  })
  return { quit, steps, tracked }
}

test('a confirmed Quit reports it, then stops the host before the app leaves', async () => {
  const { quit, steps, tracked } = setup()
  await quit.request()
  assert.deepEqual(steps, ['ask', 'stop host', 'quit app'])
  assert.deepEqual(tracked, [{ event: 'app_quit', outcome: 'quit' }])
})

test('a Quit canceled at the prompt keeps the app and its host running', async () => {
  const { quit, steps, tracked } = setup({ confirmed: false })
  await quit.request()
  assert.deepEqual(steps, ['ask'])
  assert.deepEqual(tracked, [{ event: 'app_quit', outcome: 'canceled' }])
})

test('a host that will not stop is reported, and the app still quits', async () => {
  const { quit, steps, tracked } = setup({ stops: false })
  await quit.request()
  assert.deepEqual(steps, ['ask', 'stop host', 'quit app'])
  assert.deepEqual(tracked.map((e) => 'outcome' in e && e.outcome), ['quit', 'stop_failed'])
})

test('a host the app does not run (Linux, one started by hand) is left alone, without asking', async () => {
  const { quit, steps, tracked } = setup({ ownsService: false })
  await quit.request()
  assert.deepEqual(steps, ['quit app'])
  assert.deepEqual(tracked, [])
})

test('a second Quit while the prompt is up asks only once', async () => {
  const { quit, steps } = setup()
  await Promise.all([quit.request(), quit.request()])
  assert.deepEqual(steps, ['ask', 'stop host', 'quit app'])
})

test('Quit never waits for telemetry from a host that has not attached', { timeout: 1000 }, async () => {
  const steps: string[] = []
  const quit = new FullQuit({
    host: { ownsService: true, local: null, quit: async () => { steps.push('stop'); return true } },
    confirm: async () => true,
    track: () => new Promise(() => {}),
    quit: () => steps.push('quit'),
  })
  await quit.request()
  assert.deepEqual(steps, ['stop', 'quit'])
})
