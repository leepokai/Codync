import assert from 'node:assert/strict'
import { test } from 'node:test'
import { targetComputerChanged, validate } from '../main/ssh-profile.ts'
import { newSSHProfile } from './ssh.ts'

test('a container command prefix is optional, printable ASCII without single quotes', () => {
  const profile = { ...newSSHProfile(), host: 'vps' }
  assert.equal(validate(profile), null)
  assert.equal(validate({ ...profile, hostCommandPrefix: 'docker exec -i codync' }), null)
  assert.equal(validate({ ...profile, hostCommandPrefix: 'incus exec vm --' }), null)
  assert.ok(validate({ ...profile, hostCommandPrefix: "docker exec 'codync'" })?.includes('single quotes'))
  assert.ok(validate({ ...profile, hostCommandPrefix: 'docker\nexec' })?.includes('single quotes'))
  assert.ok(validate({ ...profile, hostCommandPrefix: '' })?.includes('single quotes'))
})

test('a tab or newline in the prefix is refused', () => {
  const profile = { ...newSSHProfile(), host: 'vps' }
  assert.ok(validate({ ...profile, hostCommandPrefix: 'docker\texec' }))
  assert.ok(validate({ ...profile, hostCommandPrefix: 'x'.repeat(201) }))
})

test('editing the container command learns the target computer identity again', () => {
  const profile = { ...newSSHProfile(), host: 'vps' }
  assert.equal(targetComputerChanged(profile, { ...profile, host: 'other' }), true)
  assert.equal(targetComputerChanged(profile, { ...profile, user: 'alice' }), true)
  assert.equal(targetComputerChanged(profile, { ...profile, port: 2222 }), true)
  assert.equal(targetComputerChanged(profile, { ...profile, hostCommandPrefix: 'docker exec -i codync' }), true)
  const prefixed = { ...profile, hostCommandPrefix: 'docker exec -i codync' }
  assert.equal(targetComputerChanged(prefixed, { ...prefixed, hostCommandPrefix: null }), true)
  assert.equal(targetComputerChanged(prefixed, { ...prefixed, hostCommandPrefix: 'incus exec vm --' }), true)
  assert.equal(targetComputerChanged(prefixed, { ...prefixed }), false)
})
