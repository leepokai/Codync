import assert from 'node:assert/strict'
import { test } from 'node:test'
import { HEALTH_PROBE_TIMEOUT_MS, TUNNEL_DEADLINE_MS, waitForTunnel } from '../main/ssh-tunnel-wait.ts'

/** A fake clock: probes and sleeps advance it instead of waiting. */
function clock() {
  let t = 0
  return { now: () => t, advance: (ms: number) => { t += ms }, sleep: async (ms: number) => { t += ms } }
}

test('a tunnel whose health answer takes over a second on a slow link still connects', async () => {
  const c = clock()
  const roundTrip = 2400
  const timeouts: number[] = []
  const health = await waitForTunnel({
    probe: async (timeoutMs) => {
      timeouts.push(timeoutMs)
      if (roundTrip > timeoutMs) { c.advance(timeoutMs); return null }
      c.advance(roundTrip)
      return { computerId: 'box' }
    },
    waiting: () => true,
    now: c.now,
    sleep: c.sleep,
  })
  assert.deepEqual(health, { computerId: 'box' })
  assert.deepEqual(timeouts, [HEALTH_PROBE_TIMEOUT_MS])
})

test('ssh that takes 20 s to sign in on a slow link is still waited for', async () => {
  const c = clock()
  const health = await waitForTunnel({
    // Refused at once until ssh opens its listener.
    probe: async () => (c.now() >= 20_000 ? { computerId: 'box' } : null),
    waiting: () => true,
    now: c.now,
    sleep: c.sleep,
  })
  assert.deepEqual(health, { computerId: 'box' })
})

test('a tunnel that never answers gives up at the deadline, its last probe cut to the time left', async () => {
  const c = clock()
  const timeouts: number[] = []
  const health = await waitForTunnel({
    probe: async (timeoutMs) => { timeouts.push(timeoutMs); c.advance(timeoutMs); return null },
    waiting: () => true,
    now: c.now,
    sleep: c.sleep,
  })
  assert.equal(health, null)
  assert.ok(c.now() <= TUNNEL_DEADLINE_MS + 250)
  assert.ok(timeouts.every((t) => t > 0 && t <= HEALTH_PROBE_TIMEOUT_MS))
})

test('waiting stops as soon as ssh exits or the attempt is cancelled', async () => {
  const c = clock()
  let probes = 0
  const health = await waitForTunnel({
    probe: async () => { probes++; return null },
    waiting: () => probes < 3,
    now: c.now,
    sleep: c.sleep,
  })
  assert.equal(health, null)
  assert.equal(probes, 3)
})
