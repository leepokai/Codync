import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { test } from 'node:test'
import { hostAttached } from './host-attached.ts'

const settle = () => new Promise((r) => setImmediate(r))

class FakeHost extends EventEmitter {
  local: object | null = null
  readonly calls: string[] = []

  /** Like `HostController.call`: refuses until the host has answered. */
  call(event: string) {
    if (!this.local) return Promise.reject(new Error('The host isn’t running'))
    this.calls.push(event)
    return Promise.resolve()
  }

  attach(local: object | null) {
    this.local = local
    this.emit('change')
  }
}

test('what the app reports before its host answers goes out once it does, in order', async () => {
  const host = new FakeHost()
  const sent = ['ssh_kex_gap', 'ssh_connect_problem'].map((event) => hostAttached(host).then(() => host.call(event)))
  // Still starting: a change without a host to call.
  host.emit('change')
  await settle()
  assert.deepEqual(host.calls, [])
  assert.equal(host.listenerCount('change'), 1)
  host.attach({})
  await Promise.all(sent)
  assert.deepEqual(host.calls, ['ssh_kex_gap', 'ssh_connect_problem'])
  assert.equal(host.listenerCount('change'), 0)
})

test('with the host up there is nothing to wait for, and one that was taken out is waited for again', async () => {
  const host = new FakeHost()
  host.attach({})
  await hostAttached(host)
  host.attach(null)
  let attached = false
  const again = hostAttached(host).then(() => { attached = true })
  await settle()
  assert.equal(attached, false)
  host.attach({})
  await again
  assert.equal(attached, true)
})
