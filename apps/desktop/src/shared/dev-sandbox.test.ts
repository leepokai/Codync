import assert from 'node:assert/strict'
import { test } from 'node:test'
import { devClerkSecretKey, orphanTestAccounts, sandboxCloudMode, sandboxLabel, sandboxName, sandboxPorts, staleCiAccounts } from './dev-sandbox.ts'

test('sandbox ports skip the ones other sandboxes hold and never reach Codync or Codync Dev', () => {
  const ports = sandboxPorts([19300, 19302])
  assert.deepEqual(ports.slice(0, 2), [19301, 19303])
  assert.equal(ports.length, 98)
  assert.ok(ports.every((port) => port >= 19300 && port <= 19399))
})

test('a sandbox is named after its worktree folder', () => {
  assert.equal(sandboxName('feat details/panel'), 'feat-details-panel')
  assert.equal(sandboxLabel('Codync Dev', '/Users/me/.codync-dev-feat-x'), 'Codync Dev (feat-x)')
  assert.equal(sandboxLabel('Codync Dev', 'C:\\Users\\me\\box\\'), 'Codync Dev (box)')
})

test('a sandbox only ever takes a Clerk development key, from the environment first', () => {
  assert.equal(devClerkSecretKey(undefined, undefined), null)
  assert.equal(devClerkSecretKey(undefined, 'OTHER=1\nCODYNC_CLERK_SECRET_KEY="sk_test_abc"\n'), 'sk_test_abc')
  assert.equal(devClerkSecretKey(' sk_test_env ', 'CODYNC_CLERK_SECRET_KEY=sk_test_file'), 'sk_test_env')
  assert.equal(devClerkSecretKey(undefined, 'CLERK_SECRET_KEY=sk_live_other'), null)
  assert.throws(() => devClerkSecretKey('sk_live_x', undefined), /sk_test_/)
  assert.throws(() => devClerkSecretKey(undefined, 'CODYNC_CLERK_SECRET_KEY=sk_live_x'), /sk_test_/)
})

test('a sandbox uses the dev cloud only when asked, and its own on a branch that changes cloud/', () => {
  const mode = (o: Partial<Parameters<typeof sandboxCloudMode>[0]>) => sandboxCloudMode({ changesCloud: false, windows: false, ...o })
  assert.equal(mode({}), 'off')
  assert.equal(mode({ changesCloud: true }), 'local')
  assert.equal(mode({ localCloud: true }), 'local')
  assert.equal(mode({ changesCloud: true, cloud: true }), 'dev')
  assert.equal(mode({ changesCloud: true, windows: true }), 'off')
})

test('only sandbox test accounts no sandbox folder here owns are orphans', () => {
  const users = [
    { id: 'kept', emails: ['sandbox-feat-x+clerk_test@example.com'] },
    { id: 'kept-case', emails: ['sandbox-fix-y+clerk_test@example.com'] },
    { id: 'orphan', emails: ['sandbox-gone+clerk_test@example.com'], computer: 'here' },
    { id: 'person', emails: ['someone@example.com'] },
    { id: 'mixed', emails: ['sandbox-gone2+clerk_test@example.com', 'someone@example.com'] },
    { id: 'lookalike', emails: ['sandbox-a+clerk_test@example.com.evil.dev'] },
    { id: 'other-test', emails: ['me+clerk_test@example.com'] },
    { id: 'no-email', emails: [] },
  ]
  assert.deepEqual(orphanTestAccounts(users, ['feat-x', 'Fix-Y'], 'here', 0).map((u) => u.id), ['orphan'])
})

test('a CI run keeps its test account until it is surely over', () => {
  const account = (id: string, createdAt: number) => ({ id, emails: [`sandbox-${id}+clerk_test@example.com`], createdAt })
  const now = 10 * 60 * 60 * 1000
  const users = [account('ci-1-1', now - 60_000), account('ci-2-1', now - 3 * 60 * 60 * 1000), { ...account('feat-x', now - 60_000), computer: 'here' }]
  assert.deepEqual(orphanTestAccounts(users, [], 'here', now).map((u) => u.id), ['ci-2-1', 'feat-x'])
})

test("another computer's sandbox keeps its account until it has long been idle", () => {
  const day = 24 * 60 * 60 * 1000
  const now = 100 * day
  const users = [
    { id: 'mine', emails: ['sandbox-a+clerk_test@example.com'], computer: 'here', createdAt: now - 60_000 },
    { id: 'theirs-live', emails: ['sandbox-b+clerk_test@example.com'], computer: 'there', createdAt: 0, lastActiveAt: now - day },
    { id: 'untagged-live', emails: ['sandbox-c+clerk_test@example.com'], createdAt: now - day },
    { id: 'theirs-idle', emails: ['sandbox-d+clerk_test@example.com'], computer: 'there', createdAt: 0, lastActiveAt: now - 15 * day },
    { id: 'untagged-idle', emails: ['sandbox-e+clerk_test@example.com'], createdAt: now - 15 * day },
  ]
  assert.deepEqual(orphanTestAccounts(users, [], 'here', now).map((u) => u.id), ['mine', 'theirs-idle', 'untagged-idle'])
})

test('a CI cleanup sweeps only the CI test accounts older than any CI job', () => {
  const now = 10 * 60 * 60 * 1000
  const users = [
    { id: 'running', emails: ['sandbox-ci-1-1-android+clerk_test@example.com'], createdAt: now - 60_000 },
    { id: 'left', emails: ['sandbox-ci-2-1-1+clerk_test@example.com'], createdAt: now - 3 * 60 * 60 * 1000 },
    { id: 'worktree', emails: ['sandbox-feat-x+clerk_test@example.com'], createdAt: 0 },
    { id: 'mixed', emails: ['sandbox-ci-3-1-1+clerk_test@example.com', 'someone@example.com'], createdAt: 0 },
    { id: 'fixed', emails: ['cloud-e2e+clerk_test@example.com'], createdAt: 0 },
  ]
  assert.deepEqual(staleCiAccounts(users, now).map((u) => u.id), ['left'])
})
