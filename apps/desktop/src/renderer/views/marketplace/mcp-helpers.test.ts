import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Backend } from '../../../shared/models.ts'
import { effectiveProfile, isLoginSignedIn, loginOptions, stateMeta } from './mcp-helpers.ts'

const tr = (t: string) => t

const sampleBackend = (overrides: Partial<Backend> = {}): Backend => ({
  id: 'claude',
  name: 'Claude Code',
  available: true,
  command: 'claude',
  installHint: '',
  signedIn: true,
  agentMcp: true,
  defaultLoginProfile: { name: 'Personal' },
  loginProfiles: [
    { id: 'work', kind: 'account', name: 'Work', signedIn: true },
    { id: 'out', kind: 'account', name: null, signedIn: false },
    { id: 'key', kind: 'apiKey', name: 'Team key', signedIn: false },
  ],
  ...overrides,
})

test('unknown server states fall back to Not checked without throwing', () => {
  assert.deepEqual(stateMeta('connected'), { label: 'Connected', tone: 'tertiary' })
  assert.deepEqual(stateMeta('needsAuth'), { label: 'Needs authentication', tone: 'attention' })
  assert.deepEqual(stateMeta('failed'), { label: 'Failed', tone: 'danger' })
  assert.deepEqual(stateMeta('futureState'), { label: 'Not checked', tone: 'tertiary' })
})

test('removed login profiles fall back to the default login', () => {
  const backend = sampleBackend()
  assert.equal(effectiveProfile(backend, ''), '')
  assert.equal(effectiveProfile(backend, 'work'), 'work')
  assert.equal(effectiveProfile(backend, 'deleted-id'), '')
})

test('API key profiles without keys still count as not needing account sign-in', () => {
  const backend = sampleBackend({ signedIn: false })
  assert.equal(isLoginSignedIn(backend, ''), false)
  assert.equal(isLoginSignedIn(backend, 'work'), true)
  assert.equal(isLoginSignedIn(backend, 'out'), false)
  assert.equal(isLoginSignedIn(backend, 'key'), true)
})

test('loginOptions uses custom default login name, unnamed fallback, and API key suffix', () => {
  assert.deepEqual(loginOptions(sampleBackend(), tr), [
    { id: '', label: 'Personal' },
    { id: 'work', label: 'Work' },
    { id: 'out', label: 'New login profile' },
    { id: 'key', label: 'Team key · Shared setup only' },
  ])
  assert.equal(loginOptions(sampleBackend({ defaultLoginProfile: undefined }), tr)[0]?.label, 'Default login')
})
