#!/usr/bin/env node
// Tests the lock one run at a time drives phones under (maestro-lock.mjs), on one of its own: node tools/maestro-lock-test.mjs
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { after, beforeEach, mock, test } from 'node:test'

const home = mkdtempSync(join(tmpdir(), 'maestro-lock-test-'))
process.env.MAESTRO_LOCK_ROOT = join(home, 'made')
const LOCK = join(process.env.MAESTRO_LOCK_ROOT, 'maestro.lock')
after(() => rmSync(home, { recursive: true }))
const { lock, lockInTurn } = await import('./maestro-lock.mjs')

/** The lock another run took. */
const another = (files) => {
  mkdirSync(LOCK, { recursive: true })
  for (const [name, text] of Object.entries(files)) writeFileSync(join(LOCK, name), text)
}
const pid = () => readFileSync(join(LOCK, 'pid'), 'utf8')
/** A process that has ended. */
const gone = String(spawnSync(process.execPath, ['-e', '']).pid)
const held = { code: 'EEXIST', message: /drives this computer's phones \(.*\): wait for it\.$/ }

beforeEach(() => rmSync(LOCK, { recursive: true, force: true }))

test('one run has it until it lets go', () => {
  const release = lock()
  assert.equal(readFileSync(join(LOCK, 'owner'), 'utf8'), resolve(import.meta.dirname, '..'))
  assert.throws(lock, held)
  release()
  assert.equal(existsSync(LOCK), false)
  lock()()
})

for (const [whose, files] of [
  ['a run that is gone', { owner: home, pid: gone }],
  ['a worktree that is gone', { owner: join(home, 'deleted'), pid: String(process.pid) }],
]) {
  test(`the lock of ${whose} is taken over`, () => {
    another(files)
    lock()
    assert.equal(pid(), String(process.pid))
  })
}

test('a lock that names no run counts for an hour', () => {
  another({ owner: home })
  assert.throws(lock, held)
  const hourAgo = Date.now() / 1000 - 3700
  utimesSync(LOCK, hourAgo, hourAgo)
  lock()
})

test("letting go leaves a lock alone that is another run's by now", () => {
  const release = lock()
  another({ pid: '1' })
  release()
  assert.equal(pid(), '1')
})

test('who waits for a turn says so once, and has it as soon as the other lets go', async () => {
  const said = mock.method(console, 'error', () => {})
  another({ owner: home, pid: String(process.ppid) })
  const turn = lockInTurn(new AbortController().signal)
  assert.equal(said.mock.callCount(), 1)
  assert.match(said.mock.calls[0].arguments[0], held.message)
  rmSync(LOCK, { recursive: true })
  const release = await turn
  assert.equal(said.mock.callCount(), 1)
  assert.equal(pid(), String(process.pid))
  release()
  said.mock.restore()
})

test('a run that is stopped waits no longer', async () => {
  mock.method(console, 'error', () => {})
  another({ owner: home, pid: String(process.ppid) })
  const stop = new AbortController()
  const turn = lockInTurn(stop.signal)
  stop.abort()
  await assert.rejects(turn, { name: 'AbortError' })
  assert.equal(pid(), String(process.ppid))
  mock.restoreAll()
})

test('a stale lock cannot take unrelated files with it', () => {
  another({ pid: gone, keep: 'unrelated' })
  assert.throws(lock, { code: 'ENOTEMPTY' })
  assert.equal(readFileSync(join(LOCK, 'keep'), 'utf8'), 'unrelated')
})
