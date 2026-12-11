import assert from 'node:assert/strict'
import { test } from 'node:test'
import { computerReconnect, type ReconnectSubject } from './computer-reconnect.ts'
import type { Connection } from './bot-mirror.ts'
import type { SSHAttachment, SSHState, SSHStatus } from '../../shared/ssh.ts'

const subject = (connection: Connection, isUnreachable = true) => {
  const calls = { restart: 0 }
  const store: ReconnectSubject = { computer: { id: 'mini' }, shownConnection: connection, isUnreachable, restartStream: () => { calls.restart++ } }
  return { store, calls }
}
const offline: Connection = { kind: 'offline', message: 'x' }
const none: SSHState = { profiles: [], status: {}, attachments: [], needsLinger: [] }
const sshAt = (status: SSHStatus, attachments: SSHAttachment[] = []): SSHState => ({
  profiles: [{ id: 'p', host: 'mac-mini', port: null, user: null, identityFile: null, remotePort: 19223, computerId: 'mini', name: 'Mini' }],
  status: { p: status }, attachments, needsLinger: [],
})
const link: SSHAttachment = { profileId: 'p', baseURL: 'http://127.0.0.1:1', token: 't', computer: { id: 'mini', name: 'Mini', signKey: 's', boxKey: null } }

test('only an unreachable computer with access offers Reconnect', () => {
  assert.ok(computerReconnect(subject(offline).store, none, () => {}).reconnect)
  assert.ok(computerReconnect(subject({ kind: 'computerOffline', lastSeen: null }).store, none, () => {}).reconnect)
  // Online, connecting, asleep, waking or updating: the store doesn't read unreachable.
  assert.equal(computerReconnect(subject({ kind: 'online' }, false).store, none, () => {}).reconnect, undefined)
  assert.equal(computerReconnect(subject({ kind: 'computerOffline', lastSeen: null }, false).store, none, () => {}).reconnect, undefined)
  // No access: a retry fails the same way.
  assert.equal(computerReconnect(subject({ kind: 'unauthorized', message: 'x' }).store, none, () => {}).reconnect, undefined)
  const connecting = computerReconnect(subject({ kind: 'connecting' }, false).store, none, () => {})
  assert.equal(connecting.reconnect, undefined)
  assert.equal(connecting.connecting, true)
})

test('an SSH computer without a tunnel reconnects it and restarts the store it shows; any other restarts its stream', () => {
  const connected: string[] = []
  const away = subject(offline)
  const ssh = computerReconnect(away.store, sshAt({ kind: 'retrying', message: { phrase: 'x' } }), (id) => connected.push(id))
  ssh.reconnect?.()
  assert.deepEqual(connected, ['p'])
  assert.equal(away.calls.restart, 1)
  assert.equal(ssh.connecting, false)
  assert.equal(computerReconnect(away.store, sshAt({ kind: 'connecting', step: 'Signing in…' }), () => {}).connecting, true)
  const relay = subject({ kind: 'computerOffline', lastSeen: null })
  computerReconnect(relay.store, none, () => {}).reconnect?.()
  assert.equal(relay.calls.restart, 1)
})

test('an SSH computer whose tunnel is up but host is not reconnects the tunnel only', () => {
  const connected: string[] = []
  const linked = subject(offline)
  const ssh = computerReconnect(linked.store, sshAt({ kind: 'connected', localPort: 1 }, [link]), (id) => connected.push(id))
  ssh.reconnect?.()
  assert.deepEqual(connected, ['p'])
  assert.equal(linked.calls.restart, 0)
  // Its store's own attempt isn't the tunnel's.
  assert.equal(computerReconnect(subject({ kind: 'connecting' }, false).store, sshAt({ kind: 'connected', localPort: 1 }, [link]), () => {}).connecting, false)
})
