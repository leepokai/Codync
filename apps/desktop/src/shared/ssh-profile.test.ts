import assert from 'node:assert/strict'
import { test } from 'node:test'
import { validate } from '../main/ssh-profile.ts'
import { newSSHProfile } from './ssh.ts'

test('a container command prefix is optional, printable ASCII without single quotes', () => {
  const profile = { ...newSSHProfile(), host: 'vps' }
  assert.equal(validate(profile), null)
  assert.equal(validate({ ...profile, hostCommandPrefix: 'docker exec codync' }), null)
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
