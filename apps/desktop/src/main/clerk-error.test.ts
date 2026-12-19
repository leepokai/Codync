import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ClerkError, signInCause } from './clerk-error.ts'

test('a sign-in error names what it ran into, never its text', () => {
  assert.equal(signInCause(new ClerkError(422, 'form_identifier_not_found', 'form_identifier_not_found')), 'refused')
  assert.equal(signInCause(new ClerkError(503, 'Clerk error 503')), 'refused')
  assert.equal(signInCause(new ClerkError(0, "Can't reach sign-in. Check your connection.", undefined, 'network')), 'network')
  assert.equal(signInCause(new ClerkError(0, 'The provider said no.', undefined, 'provider')), 'provider')
  assert.equal(signInCause(new ClerkError(0, 'no kind')), 'other')
  assert.equal(signInCause(new TypeError('fetch failed')), 'network')
  assert.equal(signInCause(new DOMException('The operation timed out.', 'TimeoutError')), 'network')
  assert.equal(signInCause(new Error('something else')), 'other')
})
