import assert from 'node:assert/strict'
import { test } from 'node:test'
import { pruneOrphanAccounts, pruneSandboxes, worktreeGone } from './prune.mjs'

const recorder = () => {
  const r = { removed: [], deleted: [], logs: [], errors: [] }
  r.out = { remove: (home) => r.removed.push(home), log: (m) => r.logs.push(m), error: (m) => r.errors.push(m) }
  return r
}
const box = (name) => ({ name, home: `/home/.codync-dev-${name}` })
const noSimulators = async () => false

test('a sandbox whose Clerk test account can\'t be checked or deleted keeps its folder and fails the prune', async () => {
  const r = recorder()
  const deleteAccount = async (name) => {
    if (name === 'no-key') throw new Error('no Clerk secret key')
    if (name === 'clerk-down') throw new Error('Clerk DELETE /users/u: 500')
    return name === 'had-one'
  }
  const ok = await pruneSandboxes(['no-key', 'had-one', 'clerk-down', 'never-had'].map(box), { deleteAccount, deleteSimulators: noSimulators, ...r.out })
  assert.equal(ok, false)
  assert.deepEqual(r.removed, ['/home/.codync-dev-had-one', '/home/.codync-dev-never-had'])
  assert.match(r.errors[0], /Kept the sandbox no-key: its Clerk test account wasn't deleted \(no Clerk secret key\)/)
  assert.match(r.errors[1], /Kept the sandbox clerk-down/)
  assert.match(r.logs[1], /never-had .*which had no Clerk test account/)
})

test('a failed simulator delete keeps the folder too', async () => {
  const r = recorder()
  const ok = await pruneSandboxes([box('a')], { deleteAccount: async () => true, deleteSimulators: async () => { throw new Error('busy') }, ...r.out })
  assert.equal(ok, false)
  assert.deepEqual(r.removed, [])
})

test('every deleted sandbox is a successful prune', async () => {
  const r = recorder()
  assert.equal(await pruneSandboxes([box('a')], { deleteAccount: async () => true, deleteSimulators: async () => true, ...r.out }), true)
  assert.deepEqual(r.removed, ['/home/.codync-dev-a'])
})

test('ownerless test accounts are deleted, only listed on a dry run, and a Clerk failure fails the prune', async () => {
  const users = [
    { id: 'u1', emails: ['sandbox-here+clerk_test@example.com'] },
    { id: 'u2', emails: ['sandbox-gone+clerk_test@example.com'], computer: 'me' },
    { id: 'u3', emails: ['someone@example.com'] },
  ]
  const real = recorder()
  assert.equal(await pruneOrphanAccounts(() => ['here'], { computer: () => 'me', listUsers: async () => users, deleteUser: async (id) => real.deleted.push(id), ...real.out }, { dryRun: false }), true)
  assert.deepEqual(real.deleted, ['u2'])

  const dry = recorder()
  assert.equal(await pruneOrphanAccounts(() => ['here'], { computer: () => 'me', listUsers: async () => users, deleteUser: async (id) => dry.deleted.push(id), ...dry.out }, { dryRun: true }), true)
  assert.deepEqual(dry.deleted, [])
  assert.match(dry.logs[0], /sandbox-gone/)

  const failing = recorder()
  assert.equal(await pruneOrphanAccounts(() => ['here'], { computer: () => 'me', listUsers: async () => users, deleteUser: async () => { throw new Error('500') }, ...failing.out }, { dryRun: false }), false)
  const noKey = recorder()
  assert.equal(await pruneOrphanAccounts(() => [], { computer: () => 'me', listUsers: async () => { throw new Error('no Clerk secret key') }, deleteUser: async () => {}, ...noKey.out }, { dryRun: false }), false)
  assert.match(noKey.errors[0], /weren't checked \(no Clerk secret key\)/)
})

test('a sandbox that starts while the accounts are listed keeps its account', async () => {
  const r = recorder()
  const names = ['here']
  const users = [{ id: 'u1', emails: ['sandbox-new+clerk_test@example.com'], computer: 'me' }, { id: 'u2', emails: ['sandbox-late+clerk_test@example.com'], computer: 'me' }]
  const listUsers = async () => { names.push('new'); return users }
  const deleteUser = async (id) => r.deleted.push(id)
  assert.equal(await pruneOrphanAccounts(() => names, { computer: () => 'me', listUsers, deleteUser, ...r.out }, { dryRun: false }), true)
  assert.deepEqual(r.deleted, ['u2'])
})

test("a live sandbox on another computer keeps its account: it has no folder here", async () => {
  const r = recorder()
  const users = [
    { id: 'theirs', emails: ['sandbox-elsewhere+clerk_test@example.com'], computer: 'other', createdAt: Date.now() - 60_000, lastActiveAt: Date.now() },
    { id: 'mine', emails: ['sandbox-gone+clerk_test@example.com'], computer: 'me', createdAt: Date.now() - 60_000 },
  ]
  assert.equal(await pruneOrphanAccounts(() => [], { computer: () => 'me', listUsers: async () => users, deleteUser: async (id) => r.deleted.push(id), ...r.out }, { dryRun: false }), true)
  assert.deepEqual(r.deleted, ['mine'])
})

test('a sandbox\'s worktree is gone when its folder or its .git is', () => {
  const there = new Set(['/w/kept', '/w/kept/.git', '/w/half'])
  const exists = (path) => there.has(path)
  assert.equal(worktreeGone('/w/missing', exists), true)
  assert.equal(worktreeGone('/w/half', exists), true, 'a removal cut short')
  assert.equal(worktreeGone('/w/kept', exists), false)
})
