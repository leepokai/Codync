import assert from 'node:assert/strict'
import { test } from 'node:test'
import { normalizePullRequest, pullLabel, pullTip } from './pull-request.ts'

test("a thread's pull request reads its number, link, state, checks and review, and nothing it can't read", () => {
  const raw = { number: 684, url: 'https://github.com/o/r/pull/684', state: 'merged', checks: 'passing', review: 'approved' }
  assert.deepEqual(normalizePullRequest(raw), raw)
  assert.deepEqual(normalizePullRequest({ ...raw, checks: 'weird', review: undefined }), { ...raw, checks: null, review: null })
  assert.equal(normalizePullRequest({ ...raw, state: 'reopened' }), null, 'a state this app does not know')
  assert.equal(normalizePullRequest({ ...raw, url: 'javascript:alert(1)' }), null, 'only an https link opens')
  assert.equal(normalizePullRequest(undefined), null, 'an older host says none')
})

test('its label names the number, the state, the checks and the review, each translated', () => {
  const pr = { number: 7, url: 'https://github.com/o/r/pull/7', state: 'draft' as const, checks: 'failing' as const, review: null }
  assert.equal(pullLabel(pr, (t) => t), 'Pull request #7, Draft, Checks failing')
  assert.equal(pullLabel({ ...pr, checks: null, review: 'changesRequested' }, (t) => `«${t}»`), '«Pull request #{number}, {status}»'.replace('{number}', '7').replace('{status}', '«Draft», «Changes requested»'))
})

test('its tooltip is the number and the state, then the checks', () => {
  const pr = { number: 696, url: 'https://github.com/o/r/pull/696', state: 'merged' as const, checks: null, review: null }
  assert.equal(pullTip(pr, (t) => t), '#696 · Merged')
  assert.equal(pullTip({ ...pr, state: 'open', checks: 'failing' }, (t) => t), '#696 · In review · Checks failing')
})
